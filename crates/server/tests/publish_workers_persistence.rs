use std::time::Duration;

use futures_util::StreamExt;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::workers::{publish_announcement_reaction_worker, push_conversation_worker};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

const ACTIVE: i64 = 9_681_001;
const IDLE: i64 = 9_681_002;
const AUTHOR: i64 = 9_681_003;
const MISSING: i64 = 9_681_999;
const ANNOUNCEMENT: i64 = 9_681_100;
const CONVERSATION: i64 = 9_681_200;
const ACCOUNT_CONVERSATION: i64 = 9_681_300;
const STATUS: i64 = 9_681_400;

async fn connect() -> Option<(PgPool, ConnectionManager, redis::Client)> {
    let pool = crate::support::db::pg().await?;
    let client = crate::support::db::redis_client("TEST_REDIS_URL", "redis://127.0.0.1:6379")?;
    let manager = ConnectionManager::new(client.clone()).await.ok()?;
    Some((pool, manager, client))
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [(ACTIVE, "active"), (IDLE, "idle"), (AUTHOR, "author")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("publishworker-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    for (account, signed_in) in [(ACTIVE, true), (IDLE, false)] {
        sqlx::query(
            "INSERT INTO users (account_id, email, encrypted_password, created_at, updated_at, \
             current_sign_in_at, confirmed_at) \
             VALUES ($1, $2, '', now(), now(), $3, now())",
        )
        .bind(account)
        .bind(format!("publishworker-{account}@example.com"))
        .bind(if signed_in {
            Some(chrono::Utc::now().naive_utc())
        } else {
            None
        })
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO announcements (id, text, published, created_at, updated_at) \
         VALUES ($1, 'hello', true, now(), now())",
    )
    .bind(ANNOUNCEMENT)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query("INSERT INTO conversations (id, created_at, updated_at) VALUES ($1, now(), now())")
        .bind(CONVERSATION)
        .execute(pool)
        .await
        .unwrap();

    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, conversation_id, created_at, updated_at) \
         VALUES ($1, $2, 'hi', 3, $3, now(), now())",
    )
    .bind(STATUS)
    .bind(AUTHOR)
    .bind(CONVERSATION)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO account_conversations \
         (id, account_id, conversation_id, participant_account_ids, status_ids, last_status_id, unread) \
         VALUES ($1, $2, $3, ARRAY[$4]::bigint[], ARRAY[$5]::bigint[], $5, true)",
    )
    .bind(ACCOUNT_CONVERSATION)
    .bind(ACTIVE)
    .bind(CONVERSATION)
    .bind(AUTHOR)
    .bind(STATUS)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM announcement_reactions WHERE announcement_id = $1")
        .bind(ANNOUNCEMENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM announcements WHERE id = $1")
        .bind(ANNOUNCEMENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_conversations WHERE id = $1")
        .bind(ACCOUNT_CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id = ANY($1)")
        .bind(vec![ACTIVE, IDLE, AUTHOR])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![ACTIVE, IDLE, AUTHOR])
        .execute(pool)
        .await;
    let _: Result<i64, _> = redis.del(format!("subscribed:timeline:{ACTIVE}")).await;
    let _: Result<i64, _> = redis.del(format!("subscribed:timeline:{IDLE}")).await;
}

#[tokio::test]
async fn the_publishers_reach_only_the_channels_upstream_reaches() {
    let Some((pool, mut redis, client)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool).await;
    let renderer = Renderer::shared();

    let _: () = redis
        .set(format!("subscribed:timeline:{ACTIVE}"), "1")
        .await
        .unwrap();

    let mut pubsub = client.get_async_pubsub().await.unwrap();
    pubsub
        .subscribe(format!("timeline:direct:{ACTIVE}"))
        .await
        .unwrap();
    pubsub
        .subscribe(format!("timeline:{ACTIVE}"))
        .await
        .unwrap();
    pubsub.subscribe(format!("timeline:{IDLE}")).await.unwrap();
    let mut messages = pubsub.on_message();

    push_conversation_worker::perform(
        &pool,
        &mut redis,
        renderer,
        ACCOUNT_CONVERSATION,
        chrono::Utc::now(),
    )
    .await
    .unwrap();

    let conversation = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .expect("a conversation event")
        .expect("pubsub message");
    assert_eq!(
        conversation.get_channel_name(),
        format!("timeline:direct:{ACTIVE}")
    );
    let body: serde_json::Value =
        serde_json::from_str(&conversation.get_payload::<String>().unwrap()).unwrap();
    assert_eq!(body["event"], "conversation");
    assert_eq!(body["payload"]["id"], ACCOUNT_CONVERSATION.to_string());
    assert_eq!(body["payload"]["unread"], true);

    publish_announcement_reaction_worker::perform(&pool, &mut redis, renderer, ANNOUNCEMENT, "🐘")
        .await
        .unwrap();

    let reaction = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .expect("a reaction event")
        .expect("pubsub message");
    assert_eq!(
        reaction.get_channel_name(),
        format!("timeline:{ACTIVE}"),
        "an account with no subscribed: key is never published to"
    );
    let body: serde_json::Value =
        serde_json::from_str(&reaction.get_payload::<String>().unwrap()).unwrap();
    assert_eq!(body["event"], "announcement.reaction");
    assert_eq!(body["payload"]["name"], "🐘");
    assert_eq!(
        body["payload"]["count"], 0,
        "a name nobody has reacted with renders the unsaved reaction"
    );
    assert_eq!(body["payload"]["announcement_id"], ANNOUNCEMENT.to_string());
    assert!(
        body["payload"].get("me").is_none(),
        "no viewer means no me attribute"
    );

    push_conversation_worker::perform(&pool, &mut redis, renderer, MISSING, chrono::Utc::now())
        .await
        .expect("a missing conversation is not an error");
    publish_announcement_reaction_worker::perform(&pool, &mut redis, renderer, MISSING, "🐘")
        .await
        .expect("a missing announcement is not an error");

    cleanup(&pool, &mut redis).await;
}
