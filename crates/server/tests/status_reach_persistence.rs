use std::time::Duration;

use mastodon::app::lib::status_reach_finder::{
    find_inboxes, followers_scope, load_status, FollowersScope,
};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const AUTHOR: i64 = 9_683_000_001;
const MENTIONED: i64 = 9_683_000_002;
const FAVOURITER: i64 = 9_683_000_003;
const FOLLOWER: i64 = 9_683_000_004;
const STATUS: i64 = 9_683_000_101;
const RELAY: i64 = 9_683_000_201;
/// The relay's actor: a v5 relay belongs to an account.
const RELAY_ACTOR: i64 = 9_683_000_005;

#[tokio::test]
async fn reach_queries_and_inbox_composition_are_wired() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        return;
    };
    let ids = [AUTHOR, MENTIONED, FAVOURITER, FOLLOWER, RELAY_ACTOR];
    let _ = sqlx::query("DELETE FROM relays WHERE id=$1")
        .bind(RELAY)
        .execute(&pool)
        .await;
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&ids[..])
            .execute(&pool)
            .await;
    for table in ["mentions", "favourites"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE status_id=$1"
        )))
        .bind(STATUS)
        .execute(&pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ids[..])
        .execute(&pool)
        .await;

    for (id, name) in [
        (AUTHOR, "author"),
        (MENTIONED, "mentioned"),
        (FAVOURITER, "favouriter"),
        (FOLLOWER, "follower"),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,inbox_url,protocol,created_at,updated_at) \
             VALUES ($1,$2,$3,1,now(),now())",
        )
        .bind(id)
        .bind(format!("reach-{name}"))
        .bind(format!("https://{name}.reach.example/inbox"))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,local,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',TRUE,0,now(),now())",
    )
    .bind(STATUS)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mentions (account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(MENTIONED)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO favourites (account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(FAVOURITER)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(FOLLOWER)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts \
         (id,username,domain,uri,inbox_url,actor_type,protocol,created_at,updated_at) \
         VALUES ($1,'relay','relay.reach.example','https://relay.reach.example/actor',\
         'https://relay.reach.example/inbox','Application',1,now(),now())",
    )
    .bind(RELAY_ACTOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO relays (id,uri,account_id,inbox_url,state,created_at,updated_at) \
         VALUES ($1,'https://relay.reach.example/actor',$2,\
         'https://relay.reach.example/inbox',2,now(),now())",
    )
    .bind(RELAY)
    .bind(RELAY_ACTOR)
    .execute(&pool)
    .await
    .unwrap();

    let loaded = load_status(&pool, STATUS, false).await.unwrap();
    assert_eq!(loaded.mentioned_account_ids, [MENTIONED]);
    assert_eq!(loaded.favourites_account_ids, [FAVOURITER]);
    let inboxes = find_inboxes(&pool, STATUS, false).await.unwrap();
    for expected in [
        "https://mentioned.reach.example/inbox",
        "https://favouriter.reach.example/inbox",
        "https://follower.reach.example/inbox",
        "https://relay.reach.example/inbox",
    ] {
        assert!(inboxes.iter().any(|inbox| inbox == expected), "{inboxes:?}");
    }

    let _ = sqlx::query("DELETE FROM relays WHERE id=$1")
        .bind(RELAY)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id=$1")
        .bind(FOLLOWER)
        .execute(&pool)
        .await;
    for table in ["mentions", "favourites"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE status_id=$1"
        )))
        .bind(STATUS)
        .execute(&pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ids[..])
        .execute(&pool)
        .await;
}

const D_PARENT_AUTHOR: i64 = 9_683_100_001;
const D_AUTHOR: i64 = 9_683_100_002;
const D_REPLIER: i64 = 9_683_100_003;
const D_DELETED_REPLIER: i64 = 9_683_100_004;
const D_THREAD_FOLLOWER: i64 = 9_683_100_005;
const D_PARENT: i64 = 9_683_100_101;
const D_STATUS: i64 = 9_683_100_102;
const D_REPLY: i64 = 9_683_100_103;
const D_DELETED_REPLY: i64 = 9_683_100_104;

const D_ACCOUNTS: [i64; 5] = [
    D_PARENT_AUTHOR,
    D_AUTHOR,
    D_REPLIER,
    D_DELETED_REPLIER,
    D_THREAD_FOLLOWER,
];
const D_STATUSES: [i64; 4] = [D_PARENT, D_STATUS, D_REPLY, D_DELETED_REPLY];

async fn discard_cleanup(pool: &PgPool) {
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&D_ACCOUNTS[..])
            .execute(pool)
            .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&D_STATUSES[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&D_ACCOUNTS[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn discarded_replies_and_a_discarded_thread_parent_are_invisible() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        return;
    };
    discard_cleanup(&pool).await;

    for (id, name) in [
        (D_PARENT_AUTHOR, "parent-author"),
        (D_AUTHOR, "author"),
        (D_REPLIER, "replier"),
        (D_DELETED_REPLIER, "deleted-replier"),
        (D_THREAD_FOLLOWER, "thread-follower"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,inbox_url,protocol,created_at,updated_at) \
             VALUES ($1,$2,$3,1,now(),now())",
        )
        .bind(id)
        .bind(format!("discard-{name}"))
        .bind(format!("https://{name}.discard.example/inbox"))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,local,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',TRUE,0,now(),now())",
    )
    .bind(D_PARENT)
    .bind(D_PARENT_AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,local,visibility,reply,in_reply_to_id,in_reply_to_account_id,\
          created_at,updated_at) \
         VALUES ($1,$2,'',TRUE,0,TRUE,$3,$4,now(),now())",
    )
    .bind(D_STATUS)
    .bind(D_AUTHOR)
    .bind(D_PARENT)
    .bind(D_PARENT_AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    for (id, account, deleted) in [
        (D_REPLY, D_REPLIER, false),
        (D_DELETED_REPLY, D_DELETED_REPLIER, true),
    ] {
        sqlx::query(
            "INSERT INTO statuses \
             (id,account_id,text,local,visibility,reply,in_reply_to_id,deleted_at,\
              created_at,updated_at) \
             VALUES ($1,$2,'',TRUE,0,TRUE,$3,CASE WHEN $4 THEN now() END,now(),now())",
        )
        .bind(id)
        .bind(account)
        .bind(D_STATUS)
        .bind(deleted)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(D_THREAD_FOLLOWER)
    .bind(D_PARENT_AUTHOR)
    .execute(&pool)
    .await
    .unwrap();

    let thread_follower_inbox = "https://thread-follower.discard.example/inbox";

    let loaded = load_status(&pool, D_STATUS, false).await.unwrap();
    assert_eq!(
        loaded.replies_account_ids,
        [D_REPLIER],
        "a discarded reply's author must not be reached"
    );
    assert!(loaded.in_reply_to_local_account);
    assert_eq!(followers_scope(&loaded), FollowersScope::AuthorAndThread);
    assert!(find_inboxes(&pool, D_STATUS, false)
        .await
        .unwrap()
        .iter()
        .any(|inbox| inbox == thread_follower_inbox));

    sqlx::query("UPDATE statuses SET deleted_at=now() WHERE id=$1")
        .bind(D_PARENT)
        .execute(&pool)
        .await
        .unwrap();

    let loaded = load_status(&pool, D_STATUS, false).await.unwrap();
    assert!(
        !loaded.in_reply_to_local_account,
        "a discarded parent reads back as a nil thread"
    );
    assert_eq!(followers_scope(&loaded), FollowersScope::Author);
    let inboxes = find_inboxes(&pool, D_STATUS, false).await.unwrap();
    assert!(
        !inboxes.iter().any(|inbox| inbox == thread_follower_inbox),
        "the thread author's followers must drop out: {inboxes:?}"
    );

    discard_cleanup(&pool).await;
}
