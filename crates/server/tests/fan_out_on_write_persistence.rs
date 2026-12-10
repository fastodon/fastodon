use std::time::Duration;

use crate::support::jobs::stream_job_payloads;
use futures_util::StreamExt;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::services::fan_out_on_write_service::{self as fan_out, Options};
use mastodon::app::workers::distribution_worker;
use mastodon::models::status::StatusRow;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

const AUTHOR: i64 = 9_701_001;
const FOLLOWER: i64 = 9_701_002;
const MENTIONED: i64 = 9_701_003;
const PUBLIC_STATUS: i64 = 9_701_101;
const DIRECT_STATUS: i64 = 9_701_102;
const TAG_ID: i64 = 9_701_200;
const CONVERSATION: i64 = 9_701_300;
const QUEUE: &str = "default";

async fn connect() -> Option<(PgPool, ConnectionManager, redis::Client)> {
    let pool = crate::support::db::pg().await?;
    let client = crate::support::db::redis_client("TEST_REDIS_URL", "redis://127.0.0.1:6379")?;
    let manager = ConnectionManager::new(client.clone()).await.ok()?;
    Some((pool, manager, client))
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [
        (AUTHOR, "author"),
        (FOLLOWER, "follower"),
        (MENTIONED, "mentioned"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("fanout-{slug}"))
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO users (account_id, email, encrypted_password, created_at, updated_at, \
             current_sign_in_at, confirmed_at) \
             VALUES ($1, $2, '', now(), now(), now(), now())",
        )
        .bind(id)
        .bind(format!("fanout-{id}@example.com"))
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(FOLLOWER)
    .bind(AUTHOR)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query("INSERT INTO conversations (id, created_at, updated_at) VALUES ($1, now(), now())")
        .bind(CONVERSATION)
        .execute(pool)
        .await
        .unwrap();

    for (id, visibility, conversation) in [
        (PUBLIC_STATUS, 0, None),
        (DIRECT_STATUS, 3, Some(CONVERSATION)),
    ] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, conversation_id, \
             created_at, updated_at) \
             VALUES ($1, $2, 'hello', $3, $4, now(), now())",
        )
        .bind(id)
        .bind(AUTHOR)
        .bind(visibility)
        .bind(conversation)
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1, $2, now(), now())",
    )
    .bind(TAG_ID)
    .bind(format!("fanouttag{TAG_ID}"))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
        .bind(PUBLIC_STATUS)
        .bind(TAG_ID)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO tag_follows (account_id, tag_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(MENTIONED)
    .bind(TAG_ID)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO mentions (account_id, status_id, silent, created_at, updated_at) \
         VALUES ($1, $2, false, now(), now())",
    )
    .bind(MENTIONED)
    .bind(PUBLIC_STATUS)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM mentions WHERE status_id = ANY($1)")
        .bind(vec![PUBLIC_STATUS, DIRECT_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tag_follows WHERE tag_id = $1")
        .bind(TAG_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses_tags WHERE tag_id = $1")
        .bind(TAG_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id = $1")
        .bind(TAG_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_conversations WHERE account_id = ANY($1)")
        .bind(vec![AUTHOR, FOLLOWER, MENTIONED])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM status_stats WHERE status_id = ANY($1)")
        .bind(vec![PUBLIC_STATUS, DIRECT_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = ANY($1)")
        .bind(vec![AUTHOR, FOLLOWER, MENTIONED])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id = ANY($1)")
        .bind(vec![AUTHOR, FOLLOWER, MENTIONED])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id = ANY($1)")
        .bind(vec![AUTHOR, FOLLOWER, MENTIONED])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![AUTHOR, FOLLOWER, MENTIONED])
        .execute(pool)
        .await;
    let _: Result<i64, _> = redis
        .del(mastodon::app::services::fan_out_on_write_service::cache_key(PUBLIC_STATUS))
        .await;
    for account in [AUTHOR, FOLLOWER, MENTIONED] {
        let _: Result<i64, _> = redis
            .del(mastodon::app::lib::feed_manager::key("home", account, None))
            .await;
    }
}

async fn jobs(redis: &mut ConnectionManager, class: &str) -> Vec<serde_json::Value> {
    let ours = [AUTHOR, FOLLOWER, MENTIONED].map(serde_json::Value::from);
    let raw: Vec<String> = stream_job_payloads(redis, QUEUE).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| ours.contains(&job["args"][0]) || ours.contains(&job["args"][1]))
        .collect()
}

#[tokio::test]
async fn the_fan_out_reaches_exactly_the_recipients_each_visibility_allows() {
    let Some((pool, mut redis, client)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool).await;
    let renderer = Renderer::shared();

    let mut pubsub = client.get_async_pubsub().await.unwrap();
    for channel in [
        "timeline:public",
        "timeline:public:local",
        &format!("timeline:hashtag:fanouttag{TAG_ID}"),
    ] {
        pubsub.subscribe(channel).await.unwrap();
    }
    let mut messages = pubsub.on_message();

    distribution_worker::perform(
        &pool,
        &mut redis,
        renderer,
        PUBLIC_STATUS,
        &Options::default(),
    )
    .await
    .unwrap();
    distribution_worker::perform(&pool, &mut redis, renderer, -1, &Options::default())
        .await
        .unwrap();

    let cached = mastodon::config::cache::read(&mut redis, &fan_out::cache_key(PUBLIC_STATUS))
        .await
        .unwrap()
        .expect("the fan-out payload cache is warmed");
    assert_eq!(cached["id"], PUBLIC_STATUS.to_string());

    let inserts = jobs(&mut redis, "FeedInsertWorker").await;
    let targets: Vec<serde_json::Value> = inserts
        .iter()
        .map(|job| serde_json::json!([job["args"][1], job["args"][2]]))
        .collect();
    assert!(
        !targets.contains(&serde_json::json!([AUTHOR, "home"])),
        "deliver_to_self! pushes to the author's home inline, not through FeedInsertWorker"
    );
    let own_feed: Option<f64> = redis
        .zscore(
            mastodon::app::lib::feed_manager::key("home", AUTHOR, None),
            PUBLIC_STATUS,
        )
        .await
        .unwrap();
    assert!(
        own_feed.is_some(),
        "the author's own home feed has the status as soon as it fans out"
    );
    assert!(
        targets.contains(&serde_json::json!([FOLLOWER, "home"])),
        "followers get a home insert"
    );
    assert!(
        targets.contains(&serde_json::json!([MENTIONED, "tags"])),
        "hashtag followers get a tags insert"
    );

    let notifications = jobs(&mut redis, "LocalNotificationWorker").await;
    assert!(
        notifications.iter().any(
            |job| job["args"][0] == serde_json::json!(MENTIONED) && job["args"][3] == "mention"
        ),
        "a non-silent local mention is notified"
    );

    let mut seen = Vec::new();
    for _ in 0..3 {
        let message = tokio::time::timeout(Duration::from_secs(2), messages.next())
            .await
            .expect("a broadcast")
            .expect("pubsub message");
        let body: serde_json::Value =
            serde_json::from_str(&message.get_payload::<String>().unwrap()).unwrap();
        assert_eq!(body["event"], "update");
        seen.push(message.get_channel_name().to_owned());
    }
    seen.sort();
    assert_eq!(
        seen,
        vec![
            format!("timeline:hashtag:fanouttag{TAG_ID}"),
            "timeline:public".to_owned(),
            "timeline:public:local".to_owned(),
        ]
    );

    let status = StatusRow::find(&pool, DIRECT_STATUS).await.unwrap();
    fan_out::call(
        &pool,
        &mut redis,
        renderer,
        &status,
        &Options::default(),
        chrono::Utc::now(),
    )
    .await
    .unwrap();

    let conversations: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM account_conversations WHERE account_id = $1")
            .bind(AUTHOR)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(conversations, 1, "a direct status opens a conversation");

    assert!(
        tokio::time::timeout(Duration::from_millis(300), messages.next())
            .await
            .is_err(),
        "a direct status is never broadcast to the public timeline"
    );

    cleanup(&pool, &mut redis).await;
}
