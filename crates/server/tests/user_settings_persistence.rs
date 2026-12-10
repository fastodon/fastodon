use mastodon::models::user_settings::{UserSettings, Value};
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_638_001;
const USER_ID: i64 = 9_638_002;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

async fn merge_jobs(redis: &mut redis::aio::ConnectionManager) -> Vec<serde_json::Value> {
    mastodon::app::jobs::pending(redis, "default")
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, job)| {
            job.kind == "MultiMergeIntoOwnHomeWorker" && job.payload[0] == ACCOUNT_ID
        })
        .map(|(_, job)| job.payload)
        .collect()
}

async fn discard_merge_jobs(redis: &mut redis::aio::ConnectionManager) {
    let pending = mastodon::app::jobs::pending(redis, "default")
        .await
        .unwrap_or_default();
    for (id, job) in pending {
        if job.kind == "MultiMergeIntoOwnHomeWorker" && job.payload[0] == ACCOUNT_ID {
            let _ = mastodon::app::jobs::discard(redis, "default", &id).await;
        }
    }
}

#[tokio::test]
async fn load_and_save_use_the_live_user_row() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    discard_merge_jobs(&mut redis).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'user-settings-persistence', now(), now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id, account_id, email, settings, created_at, updated_at) \
         VALUES ($1, $2, 'user-settings-persistence@example.com', \
                 '{\"web.trends\":false,\"theme\":\"contrast\"}', now(), now())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();

    let mut settings = UserSettings::load_for_user(&pool, USER_ID).await.unwrap();
    assert_eq!(settings.get("web.trends").unwrap(), Value::Bool(false));
    assert_eq!(
        settings.get("theme").unwrap(),
        Value::Str("contrast".into())
    );
    assert_eq!(
        settings
            .as_json()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["web.trends", "theme"]
    );

    settings
        .set("notification_emails.follow", Value::Bool(false))
        .unwrap();
    settings
        .save_for_user(&pool, &mut redis, USER_ID)
        .await
        .unwrap();

    let serialized: String = sqlx::query_scalar("SELECT settings FROM users WHERE id = $1")
        .bind(USER_ID)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        serialized,
        r#"{"web.trends":false,"theme":"contrast","notification_emails.follow":false}"#
    );

    let reloaded = UserSettings::load_for_user(&pool, USER_ID).await.unwrap();
    assert_eq!(
        reloaded.get("notification_emails.follow").unwrap(),
        Value::Bool(false)
    );

    // `after_commit :reload_home_feed, if: :saved_change_to_settings`, with the previous
    // display_own_posts/display_own_boosts (their defaults here: true and false).
    let merges = merge_jobs(&mut redis).await;
    assert_eq!(merges, [serde_json::json!([ACCOUNT_ID, true, false])]);
    reloaded
        .save_for_user(&pool, &mut redis, USER_ID)
        .await
        .unwrap();
    assert_eq!(merge_jobs(&mut redis).await.len(), merges.len());

    discard_merge_jobs(&mut redis).await;
    cleanup(&pool).await;
}
