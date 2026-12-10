use std::time::Duration;

use mastodon::app::lib::interaction_policy::{parse_bitmap_for_account, POLICY_FLAGS};
use mastodon::config::Routes;
use serde_json::json;
use sqlx::postgres::PgPoolOptions;

const ACCOUNT_ID: i64 = 9_639_001;

#[tokio::test]
async fn parser_loads_the_account_uri_context() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };

    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await;
    sqlx::query(
        "INSERT INTO accounts \
           (id, username, domain, uri, followers_url, following_url, created_at, updated_at) \
         VALUES ($1, 'policy-parser', 'remote.example', \
                 'https://remote.example/users/policy-parser', \
                 'https://remote.example/users/policy-parser/followers', \
                 'https://remote.example/users/policy-parser/following', now(), now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();

    let json = json!({
        "automaticApproval": [
            "https://remote.example/users/policy-parser/followers",
            "https://remote.example/users/policy-parser"
        ],
        "manualApproval": "https://remote.example/users/policy-parser/following"
    });
    let bitmap = parse_bitmap_for_account(
        &pool,
        &Routes::new("local.example", true),
        ACCOUNT_ID,
        Some(&json),
    )
    .await
    .unwrap();

    let flag = |name| POLICY_FLAGS.iter().find(|(key, _)| *key == name).unwrap().1;
    assert_eq!(
        bitmap,
        (((flag("followers")) as i64) << 16) | flag("following") as i64
    );

    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
}
