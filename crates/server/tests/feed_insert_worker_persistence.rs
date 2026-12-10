use crate::support::jobs::stream_job_payloads;
use mastodon::app::helpers::database_helper::Database;
use mastodon::app::lib::feed_manager::{clean_feeds, key, timeline_size};
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::workers::feed_insert_worker;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

const FOLLOWER: i64 = 9_671_001;
const AUTHOR: i64 = 9_671_002;
const MISSING: i64 = 9_671_999;
const LIST_ID: i64 = 9_671_100;
const STATUS: i64 = 9_671_201;
const QUEUE: &str = "default";

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool, notify: bool) {
    for (id, slug) in [(FOLLOWER, "follower"), (AUTHOR, "author")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("feedinsert-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO users (account_id, email, encrypted_password, created_at, updated_at, \
         current_sign_in_at, confirmed_at) \
         VALUES ($1, $2, '', now(), now(), now(), now())",
    )
    .bind(FOLLOWER)
    .bind(format!("feedinsert-{FOLLOWER}@example.com"))
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, notify, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(FOLLOWER)
    .bind(AUTHOR)
    .bind(notify)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
         VALUES ($1, $2, 'hello', 0, now(), now())",
    )
    .bind(STATUS)
    .bind(AUTHOR)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO lists (id, account_id, title, replies_policy, exclusive, created_at, updated_at) \
         VALUES ($1, $2, 'friends', 0, false, now(), now())",
    )
    .bind(LIST_ID)
    .bind(FOLLOWER)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO list_accounts (list_id, account_id, follow_id) \
         SELECT $1, $2, id FROM follows WHERE account_id = $3 AND target_account_id = $2",
    )
    .bind(LIST_ID)
    .bind(AUTHOR)
    .bind(FOLLOWER)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM list_accounts WHERE list_id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = ANY($1)")
        .bind(vec![FOLLOWER, AUTHOR])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id = ANY($1)")
        .bind(vec![FOLLOWER, AUTHOR])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id = ANY($1)")
        .bind(vec![FOLLOWER, AUTHOR])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![FOLLOWER, AUTHOR])
        .execute(pool)
        .await;
    let _ = clean_feeds(redis, "home", &[FOLLOWER]).await;
    let _ = clean_feeds(redis, "list", &[LIST_ID]).await;
}

async fn queued_local_notifications(redis: &mut ConnectionManager) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, QUEUE).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == "LocalNotificationWorker")
        .filter(|job| job["args"][0] == serde_json::json!(FOLLOWER))
        .collect()
}

#[tokio::test]
async fn inserting_pushes_to_every_timeline_kind_and_notifies_once() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool, true).await;
    let db = Database::new(pool.clone(), None);
    let renderer = Renderer::shared();

    let before = queued_local_notifications(&mut redis).await.len();

    feed_insert_worker::perform(&db, &mut redis, renderer, STATUS, FOLLOWER, None, false)
        .await
        .unwrap();
    let home: Vec<i64> = redis
        .zrange(key("home", FOLLOWER, None), 0, -1)
        .await
        .unwrap();
    assert_eq!(home, vec![STATUS]);

    assert_eq!(
        queued_local_notifications(&mut redis).await.len(),
        before + 1,
        "a followed original status with notify enqueues LocalNotificationWorker"
    );

    feed_insert_worker::perform(
        &db,
        &mut redis,
        renderer,
        STATUS,
        LIST_ID,
        Some("list"),
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        timeline_size(&mut redis, "list", LIST_ID, None)
            .await
            .unwrap(),
        1
    );

    feed_insert_worker::perform(
        &db,
        &mut redis,
        renderer,
        STATUS,
        FOLLOWER,
        Some("tags"),
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        queued_local_notifications(&mut redis).await.len(),
        before + 1,
        "a tags insert never notifies"
    );

    cleanup(&pool, &mut redis).await;
}

#[tokio::test]
async fn a_missing_record_or_unknown_kind_is_a_no_op() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let db = Database::new(pool.clone(), None);
    let renderer = Renderer::shared();

    feed_insert_worker::perform(&db, &mut redis, renderer, MISSING, MISSING, None, false)
        .await
        .expect("a missing status is not an error");
    feed_insert_worker::perform(
        &db,
        &mut redis,
        renderer,
        MISSING,
        MISSING,
        Some("list"),
        false,
    )
    .await
    .expect("a missing list is not an error");
    feed_insert_worker::perform(
        &db,
        &mut redis,
        renderer,
        MISSING,
        MISSING,
        Some("mentions"),
        false,
    )
    .await
    .expect("an unrecognised kind does nothing");

    assert_eq!(
        timeline_size(&mut redis, "home", MISSING, None)
            .await
            .unwrap(),
        0
    );
}
