use std::time::Duration;

use mastodon::app::lib::activitypub::forwarder::{forwardable, plan};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const SENDER: i64 = 9_686_000_001;
const AUTHOR: i64 = 9_686_000_002;
const THREAD_AUTHOR: i64 = 9_686_000_003;
const REBLOGGER_OLD: i64 = 9_686_000_004;
const REBLOGGER_NEW: i64 = 9_686_000_005;
const QUOTER: i64 = 9_686_000_006;
const DISCARDED_REBLOGGER: i64 = 9_686_000_007;
const REMOTE_REBLOGGER: i64 = 9_686_000_008;
const SHARED_FOLLOWER: i64 = 9_686_000_009;
const THREAD_FOLLOWER: i64 = 9_686_000_010;
const DISCARDED_FOLLOWER: i64 = 9_686_000_011;
const REMOTE_FOLLOWER: i64 = 9_686_000_012;
const OSTATUS_FOLLOWER: i64 = 9_686_000_013;

const THREAD: i64 = 9_686_000_101;
const STATUS: i64 = 9_686_000_102;
const REBLOG_OLD: i64 = 9_686_000_103;
const REBLOG_NEW: i64 = 9_686_000_104;
const REBLOG_DISCARDED: i64 = 9_686_000_105;
const REBLOG_REMOTE: i64 = 9_686_000_106;
const QUOTING_STATUS: i64 = 9_686_000_107;
const QUOTE: i64 = 9_686_000_201;

const ACCOUNTS: [i64; 13] = [
    SENDER,
    AUTHOR,
    THREAD_AUTHOR,
    REBLOGGER_OLD,
    REBLOGGER_NEW,
    QUOTER,
    DISCARDED_REBLOGGER,
    REMOTE_REBLOGGER,
    SHARED_FOLLOWER,
    THREAD_FOLLOWER,
    DISCARDED_FOLLOWER,
    REMOTE_FOLLOWER,
    OSTATUS_FOLLOWER,
];

const STATUSES: [i64; 7] = [
    THREAD,
    STATUS,
    REBLOG_OLD,
    REBLOG_NEW,
    REBLOG_DISCARDED,
    REBLOG_REMOTE,
    QUOTING_STATUS,
];

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM quotes WHERE id=$1")
        .bind(QUOTE)
        .execute(pool)
        .await;
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&ACCOUNTS[..])
            .execute(pool)
            .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&STATUSES[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ACCOUNTS[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn signature_and_follower_inboxes_resolve_from_the_live_graph() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        return;
    };
    cleanup(&pool).await;

    for (id, name, domain, protocol) in [
        (SENDER, "sender", Some("sender.forwarder.example"), 1),
        (AUTHOR, "author", Some("author.forwarder.example"), 1),
        (THREAD_AUTHOR, "thread-author", None, 1),
        (REBLOGGER_OLD, "reblogger-old", None, 1),
        (REBLOGGER_NEW, "reblogger-new", None, 1),
        (QUOTER, "quoter", None, 1),
        (DISCARDED_REBLOGGER, "discarded-reblogger", None, 1),
        (
            REMOTE_REBLOGGER,
            "remote-reblogger",
            Some("remote-reblogger.forwarder.example"),
            1,
        ),
        (
            SHARED_FOLLOWER,
            "shared-follower",
            Some("shared-follower.forwarder.example"),
            1,
        ),
        (
            THREAD_FOLLOWER,
            "thread-follower",
            Some("thread-follower.forwarder.example"),
            1,
        ),
        (
            DISCARDED_FOLLOWER,
            "discarded-follower",
            Some("discarded-follower.forwarder.example"),
            1,
        ),
        (
            REMOTE_FOLLOWER,
            "remote-follower",
            Some("remote-follower.forwarder.example"),
            1,
        ),
        (
            OSTATUS_FOLLOWER,
            "ostatus-follower",
            Some("ostatus-follower.forwarder.example"),
            0,
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,domain,inbox_url,protocol,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,now(),now())",
        )
        .bind(id)
        .bind(format!("forwarder-{name}"))
        .bind(domain)
        .bind(format!("https://{name}.forwarder.example/inbox"))
        .bind(protocol)
        .execute(&pool)
        .await
        .unwrap();
    }

    for (id, account_id, reblog_of_id, in_reply_to_id, deleted) in [
        (THREAD, THREAD_AUTHOR, None, None, false),
        (STATUS, AUTHOR, None, Some(THREAD), false),
        (REBLOG_OLD, REBLOGGER_OLD, Some(STATUS), None, false),
        (REBLOG_NEW, REBLOGGER_NEW, Some(STATUS), None, false),
        (
            REBLOG_DISCARDED,
            DISCARDED_REBLOGGER,
            Some(STATUS),
            None,
            true,
        ),
        (REBLOG_REMOTE, REMOTE_REBLOGGER, Some(STATUS), None, false),
        (QUOTING_STATUS, QUOTER, None, None, false),
    ] {
        sqlx::query(
            "INSERT INTO statuses \
             (id,account_id,text,local,visibility,reblog_of_id,in_reply_to_id,deleted_at,\
              created_at,updated_at) \
             VALUES ($1,$2,'',$3,0,$4,$5,CASE WHEN $6 THEN now() END,now(),now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(account_id != AUTHOR && account_id != REMOTE_REBLOGGER)
        .bind(reblog_of_id)
        .bind(in_reply_to_id)
        .bind(deleted)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO quotes \
         (id,status_id,account_id,quoted_status_id,quoted_account_id,state,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$5,1,now(),now())",
    )
    .bind(QUOTE)
    .bind(QUOTING_STATUS)
    .bind(QUOTER)
    .bind(STATUS)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();

    for (account_id, target_account_id) in [
        (SHARED_FOLLOWER, REBLOGGER_NEW),
        (SHARED_FOLLOWER, QUOTER),
        (THREAD_FOLLOWER, THREAD_AUTHOR),
        (SENDER, REBLOGGER_OLD),
        (DISCARDED_FOLLOWER, DISCARDED_REBLOGGER),
        (REMOTE_FOLLOWER, REMOTE_REBLOGGER),
        (OSTATUS_FOLLOWER, REBLOGGER_NEW),
    ] {
        sqlx::query(
            "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
             VALUES ($1,$2,now(),now())",
        )
        .bind(account_id)
        .bind(target_account_id)
        .execute(&pool)
        .await
        .unwrap();
    }

    let document = json!({
        "type": "Create",
        "signature": { "type": "RsaSignature2017" },
        "content": "<p>forward</p>"
    });
    assert!(forwardable(&document, 0));
    let with_thread = plan(&pool, SENDER, &document, STATUS).await.unwrap();
    assert_eq!(with_thread.signature_account_id, Some(THREAD_AUTHOR));
    assert_eq!(
        with_thread.payload,
        "{\"type\":\"Create\",\"signature\":{\"type\":\"RsaSignature2017\"},\"content\":\"<p>forward</p>\"}"
    );
    for included in ["shared-follower", "thread-follower"] {
        let url = format!("https://{included}.forwarder.example/inbox");
        assert!(
            with_thread.inboxes.contains(&url),
            "{:?}",
            with_thread.inboxes
        );
    }
    for excluded in [
        "sender",
        "discarded-follower",
        "remote-follower",
        "ostatus-follower",
    ] {
        let url = format!("https://{excluded}.forwarder.example/inbox");
        assert!(
            !with_thread.inboxes.contains(&url),
            "{:?}",
            with_thread.inboxes
        );
    }

    sqlx::query("UPDATE statuses SET in_reply_to_id=NULL WHERE id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await
        .unwrap();
    let without_thread = plan(&pool, SENDER, &document, STATUS).await.unwrap();
    assert_eq!(without_thread.signature_account_id, Some(REBLOGGER_NEW));
    assert!(!without_thread
        .inboxes
        .contains(&"https://thread-follower.forwarder.example/inbox".to_owned()));

    cleanup(&pool).await;
}
