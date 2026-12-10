use crate::support::jobs::stream_job_payloads;
use mastodon::app::helpers::database_helper::Database;
use mastodon::app::lib::feed_manager::{add_to_feed, clean_feeds, timeline_size};
use mastodon::app::services::mute_service;
use mastodon::app::workers::{delete_mute_worker, mute_worker};
use mastodon::models::account;
use mastodon::models::mute::Mute;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const MUTER: i64 = 9_711_001;
const TARGET: i64 = 9_711_002;
const LIST_ID: i64 = 9_711_100;
const STATUS: i64 = 9_711_200;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [(MUTER, "muter"), (TARGET, "target")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("muteservice-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(MUTER)
    .bind(TARGET)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,created_at,updated_at) \
         VALUES ($1,$2,'',now(),now())",
    )
    .bind(STATUS)
    .bind(TARGET)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO lists (id, account_id, title, replies_policy, exclusive, created_at, updated_at) \
         VALUES ($1, $2, 'friends', 0, false, now(), now())",
    )
    .bind(LIST_ID)
    .bind(MUTER)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO list_accounts (list_id, account_id, follow_id) \
         SELECT $1, $2, id FROM follows WHERE account_id = $3 AND target_account_id = $2",
    )
    .bind(LIST_ID)
    .bind(TARGET)
    .bind(MUTER)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    clean_feeds(redis, "home", &[MUTER]).await.unwrap();
    clean_feeds(redis, "list", &[LIST_ID]).await.unwrap();
    let _ = sqlx::query("DELETE FROM list_accounts WHERE list_id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM mutes WHERE account_id = ANY($1)")
        .bind(vec![MUTER, TARGET])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id = ANY($1)")
        .bind(vec![MUTER, TARGET])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![MUTER, TARGET])
        .execute(pool)
        .await;
}

async fn jobs(redis: &mut ConnectionManager, queue: &str, class: &str) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| {
            job["args"][0] == serde_json::json!(MUTER)
                || job["args"][0] == serde_json::json!(TARGET)
        })
        .collect()
}

#[tokio::test]
async fn muting_picks_its_worker_by_notification_hiding_and_unmuting_remerges() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool).await;
    for (timeline_type, timeline_id) in [("home", MUTER), ("list", LIST_ID)] {
        add_to_feed(&mut redis, timeline_type, timeline_id, STATUS, None, None)
            .await
            .unwrap();
    }
    let muter = account::find(&pool, MUTER).await.unwrap();

    assert!(
        mute_service::call(&pool, &mut redis, &muter, MUTER, None, 0)
            .await
            .unwrap()
            .is_none(),
        "an account cannot mute itself"
    );

    let before_block = jobs(&mut redis, "default", "BlockWorker").await.len();
    let before_mute = jobs(&mut redis, "default", "MuteWorker").await.len();

    let mute = mute_service::call(&pool, &mut redis, &muter, TARGET, Some(false), 0)
        .await
        .unwrap()
        .expect("a mute");
    assert!(!mute.hide_notifications);
    assert_eq!(
        jobs(&mut redis, "default", "MuteWorker").await.len(),
        before_mute + 1,
        "a mute that keeps notifications queues MuteWorker"
    );
    assert_eq!(
        jobs(&mut redis, "default", "BlockWorker").await.len(),
        before_block,
    );
    let db = Database::new(pool.clone(), None);
    mute_worker::perform(&db, &mut redis, MUTER, TARGET)
        .await
        .unwrap();
    assert_eq!(
        timeline_size(&mut redis, "home", MUTER, None)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        timeline_size(&mut redis, "list", LIST_ID, None)
            .await
            .unwrap(),
        0
    );

    let hiding = mute_service::call(&pool, &mut redis, &muter, TARGET, Some(true), 0)
        .await
        .unwrap()
        .expect("a mute");
    assert!(hiding.hide_notifications);
    assert_eq!(
        jobs(&mut redis, "default", "BlockWorker").await.len(),
        before_block + 1,
        "a mute that hides notifications queues BlockWorker instead"
    );

    assert!(Mute::find_by_pair(&pool, MUTER, TARGET)
        .await
        .unwrap()
        .is_some());

    let before_merge = jobs(&mut redis, "default", "MergeWorker").await.len();
    delete_mute_worker::perform(&pool, &mut redis, hiding.id)
        .await
        .unwrap();
    assert!(Mute::find_by_pair(&pool, MUTER, TARGET)
        .await
        .unwrap()
        .is_some());
    assert_eq!(
        jobs(&mut redis, "default", "MergeWorker").await.len(),
        before_merge
    );

    sqlx::query("UPDATE mutes SET expires_at=now() - interval '1 second' WHERE id=$1")
        .bind(hiding.id)
        .execute(&pool)
        .await
        .unwrap();
    delete_mute_worker::perform(&pool, &mut redis, hiding.id)
        .await
        .unwrap();
    assert!(Mute::find_by_pair(&pool, MUTER, TARGET)
        .await
        .unwrap()
        .is_none());

    let merges = jobs(&mut redis, "default", "MergeWorker").await;
    assert_eq!(
        merges.len(),
        before_merge + 2,
        "a followed target is merged back into home and each list it is on"
    );
    let kinds: Vec<&str> = merges
        .iter()
        .rev()
        .take(2)
        .filter_map(|job| job["args"][2].as_str())
        .collect();
    assert!(kinds.contains(&"home") && kinds.contains(&"list"));

    delete_mute_worker::perform(&pool, &mut redis, hiding.id)
        .await
        .unwrap();
    assert_eq!(
        jobs(&mut redis, "default", "MergeWorker").await.len(),
        before_merge + 2
    );

    cleanup(&pool, &mut redis).await;
}
