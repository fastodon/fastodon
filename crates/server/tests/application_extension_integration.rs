use std::time::Duration;

use futures_util::StreamExt;
use mastodon::app::lib::application_extension::{
    close_streaming_sessions, created_user_ids, destroy,
};
use sqlx::postgres::PgPoolOptions;

const APPLICATION_ID: i64 = 9_600_001;
const TOKEN_ONE: i64 = 9_600_011;
const TOKEN_TWO: i64 = 9_600_012;
const ACCOUNT_ID: i64 = 9_600_021;
const USER_ID: i64 = 9_600_022;

#[tokio::test]
async fn destroy_publishes_kill_for_every_token_before_deleting() {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let pool = match PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    {
        Ok(pool) => pool,
        Err(_) => {
            eprintln!("skipping: PostgreSQL unavailable");
            return;
        }
    };
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = match redis::Client::open(redis_url) {
        Ok(client) => client,
        Err(_) => return,
    };
    let mut manager = match redis::aio::ConnectionManager::new(client.clone()).await {
        Ok(manager) => manager,
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            return;
        }
    };

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM oauth_applications WHERE id = $1")
        .bind(APPLICATION_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications
            (id, name, uid, secret, redirect_uri, scopes, confidential, superapp)
         VALUES ($1, 'integration', 'integration-uid', 'integration-secret',
                 'https://callback.example', '', TRUE, FALSE)",
    )
    .bind(APPLICATION_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at)
         VALUES ($1, 'application-extension-integration', NOW(), NOW())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users
            (id, account_id, email, created_by_application_id, created_at, updated_at)
         VALUES ($1, $2, 'application-extension-integration@example.com', $3, NOW(), NOW())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .bind(APPLICATION_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        created_user_ids(&pool, APPLICATION_ID).await.unwrap(),
        [USER_ID]
    );
    for (id, token) in [
        (TOKEN_ONE, "integration-token-one"),
        (TOKEN_TWO, "integration-token-two"),
    ] {
        sqlx::query(
            "INSERT INTO oauth_access_tokens
                (id, application_id, resource_owner_id, token, scopes, created_at)
             VALUES ($1, $2, $3, $4, 'read', NOW())",
        )
        .bind(id)
        .bind(APPLICATION_ID)
        .bind((id == TOKEN_ONE).then_some(USER_ID))
        .bind(token)
        .execute(&pool)
        .await
        .unwrap();
    }

    let mut pubsub = client.get_async_pubsub().await.unwrap();
    pubsub
        .subscribe(format!("timeline:access_token:{TOKEN_ONE}"))
        .await
        .unwrap();
    pubsub
        .subscribe(format!("timeline:access_token:{TOKEN_TWO}"))
        .await
        .unwrap();
    let mut messages = pubsub.on_message();

    assert_eq!(
        close_streaming_sessions(&pool, &mut manager, APPLICATION_ID, Some(USER_ID))
            .await
            .unwrap(),
        [TOKEN_ONE]
    );
    let scoped = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .expect("scoped kill event")
        .expect("pubsub message");
    assert_eq!(
        scoped.get_channel_name(),
        format!("timeline:access_token:{TOKEN_ONE}")
    );
    assert_eq!(
        scoped.get_payload::<String>().unwrap(),
        r#"{"event":"kill"}"#
    );

    destroy(&pool, &mut manager, APPLICATION_ID).await.unwrap();
    let mut received = Vec::new();
    for _ in 0..2 {
        let message = tokio::time::timeout(Duration::from_secs(2), messages.next())
            .await
            .expect("kill event")
            .expect("pubsub message");
        received.push((
            message.get_channel_name().to_owned(),
            message.get_payload::<String>().unwrap(),
        ));
    }
    received.sort();
    assert_eq!(
        received,
        vec![
            (
                format!("timeline:access_token:{TOKEN_ONE}"),
                r#"{"event":"kill"}"#.to_owned(),
            ),
            (
                format!("timeline:access_token:{TOKEN_TWO}"),
                r#"{"event":"kill"}"#.to_owned(),
            ),
        ]
    );

    let applications: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM oauth_applications WHERE id = $1")
            .bind(APPLICATION_ID)
            .fetch_one(&pool)
            .await
            .unwrap();
    let tokens: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM oauth_access_tokens WHERE application_id = $1")
            .bind(APPLICATION_ID)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((applications, tokens), (0, 0));
    assert!(created_user_ids(&pool, APPLICATION_ID)
        .await
        .unwrap()
        .is_empty());

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
}
