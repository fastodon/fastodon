use mastodon::app::helpers::database_helper::Database;
use mastodon::app::lib::feed_manager::{clean_feeds, key, timeline_size};
use mastodon::app::workers::{merge_worker, tag_unmerge_worker, unmerge_worker};
use mastodon::models::feed;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

const OWNER: i64 = 9_661_001;
const AUTHOR: i64 = 9_661_002;
const MISSING: i64 = 9_661_999;
const LIST_ID: i64 = 9_661_100;
const PLAIN: i64 = 9_661_201;
const TAGGED: i64 = 9_661_202;
const TAG_ID: i64 = 9_661_300;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [(OWNER, "owner"), (AUTHOR, "author")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("mergeworker-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO users (account_id, email, encrypted_password, created_at, updated_at, \
         current_sign_in_at, confirmed_at) \
         VALUES ($1, $2, '', now(), now(), now(), now())",
    )
    .bind(OWNER)
    .bind(format!("mergeworker-{OWNER}@example.com"))
    .execute(pool)
    .await
    .unwrap();

    for (id, tagged) in [(PLAIN, false), (TAGGED, true)] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
             VALUES ($1, $2, 'hello', 0, now(), now())",
        )
        .bind(id)
        .bind(AUTHOR)
        .execute(pool)
        .await
        .unwrap();
        if tagged {
            sqlx::query(
                "INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1, $2, now(), now())",
            )
            .bind(TAG_ID)
            .bind(format!("mergeworkertag{TAG_ID}"))
            .execute(pool)
            .await
            .unwrap();
            sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
                .bind(id)
                .bind(TAG_ID)
                .execute(pool)
                .await
                .unwrap();
        }
    }

    sqlx::query(
        "INSERT INTO lists (id, account_id, title, replies_policy, exclusive, created_at, updated_at) \
         VALUES ($1, $2, 'friends', 0, false, now(), now())",
    )
    .bind(LIST_ID)
    .bind(OWNER)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM statuses_tags WHERE tag_id = $1")
        .bind(TAG_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id = $1")
        .bind(TAG_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = ANY($1)")
        .bind(vec![OWNER, AUTHOR])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id = ANY($1)")
        .bind(vec![OWNER, AUTHOR])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![OWNER, AUTHOR])
        .execute(pool)
        .await;
    let _ = clean_feeds(redis, "home", &[OWNER]).await;
    let _ = clean_feeds(redis, "list", &[LIST_ID]).await;
    let _: Result<i64, _> = redis.del(feed::regeneration_key(OWNER)).await;
}

#[tokio::test]
async fn merging_and_unmerging_move_an_authors_statuses_through_the_owned_timelines() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool).await;
    let db = Database::new(pool.clone(), None);

    feed::regeneration_in_progress(&mut redis, OWNER)
        .await
        .unwrap();

    merge_worker::perform(&db, &mut redis, AUTHOR, OWNER, None)
        .await
        .unwrap();
    assert_eq!(
        timeline_size(&mut redis, "home", OWNER, None)
            .await
            .unwrap(),
        2
    );
    assert!(
        !feed::is_regenerating(&mut redis, OWNER).await.unwrap(),
        "merging into home finishes the refresh"
    );

    merge_worker::perform(&db, &mut redis, AUTHOR, LIST_ID, Some("list"))
        .await
        .unwrap();
    assert_eq!(
        timeline_size(&mut redis, "list", LIST_ID, None)
            .await
            .unwrap(),
        2
    );

    tag_unmerge_worker::perform(&db, &mut redis, TAG_ID, OWNER)
        .await
        .unwrap();
    let after_tag: Vec<i64> = redis.zrange(key("home", OWNER, None), 0, -1).await.unwrap();
    assert_eq!(
        after_tag,
        vec![PLAIN],
        "only the statuses reachable through the tag alone are dropped"
    );

    unmerge_worker::perform(&db, &mut redis, AUTHOR, OWNER, None)
        .await
        .unwrap();
    assert_eq!(
        timeline_size(&mut redis, "home", OWNER, None)
            .await
            .unwrap(),
        0
    );

    unmerge_worker::perform(&db, &mut redis, AUTHOR, LIST_ID, Some("list"))
        .await
        .unwrap();
    assert_eq!(
        timeline_size(&mut redis, "list", LIST_ID, None)
            .await
            .unwrap(),
        0
    );

    cleanup(&pool, &mut redis).await;
}

#[tokio::test]
async fn a_missing_record_or_an_unknown_type_is_a_no_op_on_every_worker() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let db = Database::new(pool.clone(), None);

    merge_worker::perform(&db, &mut redis, MISSING, MISSING, None)
        .await
        .expect("a missing source account is not an error");
    merge_worker::perform(&db, &mut redis, MISSING, MISSING, Some("list"))
        .await
        .expect("a missing list is not an error");
    unmerge_worker::perform(&db, &mut redis, MISSING, MISSING, None)
        .await
        .expect("unmerge tolerates a missing account");
    tag_unmerge_worker::perform(&db, &mut redis, MISSING, MISSING)
        .await
        .expect("tag unmerge tolerates a missing tag");
    merge_worker::perform(&db, &mut redis, MISSING, MISSING, Some("tag"))
        .await
        .expect("an unrecognised timeline type does nothing");

    assert!(
        !feed::is_regenerating(&mut redis, MISSING).await.unwrap(),
        "a merge whose target account is gone never touches the refresh"
    );
    let _: Result<i64, _> = redis.del(feed::regeneration_key(MISSING)).await;
}
