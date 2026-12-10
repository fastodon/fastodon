use mastodon::app::lib::feed_manager::{add_to_feed, clean_feeds, key};
use mastodon::app::workers::block_worker;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

const BLOCKER: i64 = 9_784_100_001;
const TARGET: i64 = 9_784_100_002;
const OTHER: i64 = 9_784_100_003;
const USER: i64 = 9_784_100_004;
const TARGET_STATUS: i64 = 9_784_100_101;
const TARGET_REBLOGGED_STATUS: i64 = 9_784_100_102;
const OTHER_STATUS: i64 = 9_784_100_103;
const REBLOG: i64 = 9_784_100_104;
const LIST: i64 = 9_784_100_201;
const TARGET_CONVERSATION: i64 = 9_784_100_301;
const OTHER_CONVERSATION: i64 = 9_784_100_302;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    clean_feeds(redis, "home", &[BLOCKER]).await.unwrap();
    clean_feeds(redis, "list", &[LIST]).await.unwrap();
    let _ = sqlx::query("DELETE FROM notification_requests WHERE account_id=$1")
        .bind(BLOCKER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM notifications WHERE account_id=$1")
        .bind(BLOCKER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_conversations WHERE account_id=$1")
        .bind(BLOCKER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id=$1")
        .bind(LIST)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind([REBLOG, TARGET_STATUS, TARGET_REBLOGGED_STATUS, OTHER_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id=ANY($1)")
        .bind([TARGET_CONVERSATION, OTHER_CONVERSATION])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([BLOCKER, TARGET, OTHER])
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool, redis: &mut ConnectionManager) {
    for (id, username) in [
        (BLOCKER, "after-block-blocker"),
        (TARGET, "after-block-target"),
        (OTHER, "after-block-other"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(username)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO users (id,account_id,email,created_at,updated_at) \
         VALUES ($1,$2,'after-block@example.com',now(),now())",
    )
    .bind(USER)
    .bind(BLOCKER)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,reblog_of_id,created_at,updated_at) VALUES \
         ($1,$5,'',NULL,now(),now()),($2,$5,'',NULL,now(),now()),\
         ($3,$6,'',NULL,now(),now()),($4,$6,'',$2,now(),now())",
    )
    .bind(TARGET_STATUS)
    .bind(TARGET_REBLOGGED_STATUS)
    .bind(OTHER_STATUS)
    .bind(REBLOG)
    .bind(TARGET)
    .bind(OTHER)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO lists (id,account_id,title,created_at,updated_at) \
         VALUES ($1,$2,'After block',now(),now())",
    )
    .bind(LIST)
    .bind(BLOCKER)
    .execute(pool)
    .await
    .unwrap();
    for (timeline_type, timeline_id) in [("home", BLOCKER), ("list", LIST)] {
        for (status_id, reblog_of_id) in [
            (TARGET_STATUS, None),
            (OTHER_STATUS, None),
            (REBLOG, Some(TARGET_REBLOGGED_STATUS)),
        ] {
            add_to_feed(
                redis,
                timeline_type,
                timeline_id,
                status_id,
                reblog_of_id,
                Some(true),
            )
            .await
            .unwrap();
        }
    }
    for (from_account_id, activity_id) in [(TARGET, TARGET), (OTHER, OTHER)] {
        sqlx::query(
            "INSERT INTO notifications \
             (account_id,activity_id,activity_type,type,from_account_id,created_at,updated_at) \
             VALUES ($1,$2,'Account','follow',$3,now(),now())",
        )
        .bind(BLOCKER)
        .bind(activity_id)
        .bind(from_account_id)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO notification_requests \
             (account_id,from_account_id,last_status_id,created_at,updated_at) \
             VALUES ($1,$2,$3,now(),now())",
        )
        .bind(BLOCKER)
        .bind(from_account_id)
        .bind(if from_account_id == TARGET {
            TARGET_STATUS
        } else {
            OTHER_STATUS
        })
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO conversations (id,created_at,updated_at) VALUES \
         ($1,now(),now()),($2,now(),now())",
    )
    .bind(TARGET_CONVERSATION)
    .bind(OTHER_CONVERSATION)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_conversations \
         (account_id,conversation_id,participant_account_ids,status_ids) VALUES \
         ($1,$2,$4,ARRAY[]::bigint[]),($1,$3,$5,ARRAY[]::bigint[])",
    )
    .bind(BLOCKER)
    .bind(TARGET_CONVERSATION)
    .bind(OTHER_CONVERSATION)
    .bind(vec![TARGET])
    .bind(vec![OTHER])
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn clears_target_content_notifications_requests_and_conversations() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool, &mut redis).await;
    block_worker::perform(&pool, &mut redis, BLOCKER, TARGET)
        .await
        .unwrap();

    for (timeline_type, timeline_id) in [("home", BLOCKER), ("list", LIST)] {
        let ids: Vec<i64> = redis
            .zrange(key(timeline_type, timeline_id, None), 0, -1)
            .await
            .unwrap();
        assert_eq!(ids, vec![OTHER_STATUS]);
    }
    let remaining_notifications: Vec<i64> = sqlx::query_scalar(
        "SELECT from_account_id FROM notifications WHERE account_id=$1 ORDER BY from_account_id",
    )
    .bind(BLOCKER)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(remaining_notifications, vec![OTHER]);
    let remaining_requests: Vec<i64> = sqlx::query_scalar(
        "SELECT from_account_id FROM notification_requests WHERE account_id=$1 ORDER BY from_account_id",
    )
    .bind(BLOCKER)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(remaining_requests, vec![OTHER]);
    let remaining_conversations: Vec<i64> = sqlx::query_scalar(
        "SELECT conversation_id FROM account_conversations WHERE account_id=$1 ORDER BY conversation_id",
    )
    .bind(BLOCKER)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(remaining_conversations, vec![OTHER_CONVERSATION]);
    cleanup(&pool, &mut redis).await;
}
