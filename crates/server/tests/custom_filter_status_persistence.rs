use std::time::Duration;

use mastodon::error::AppError;
use mastodon::models::custom_filter_status::CustomFilterStatus;
use mastodon::models::form::status_filter_batch_action::StatusFilterBatchAction;
use sqlx::postgres::PgPoolOptions;

const OWNER_ID: i64 = 9_647_001;
const AUTHOR_ID: i64 = 9_647_002;
const SUSPENDED_AUTHOR_ID: i64 = 9_647_003;
const FILTER_ID: i64 = 9_647_004;
const STATUS_ID: i64 = 9_647_005;
const SUSPENDED_STATUS_ID: i64 = 9_647_006;
const UPDATED_STATUS_ID: i64 = 9_647_007;

#[tokio::test]
async fn custom_filter_status_persists_associations_policy_and_uniqueness() {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        eprintln!("skipping: Redis URL invalid");
        return;
    };
    let Ok(mut redis) = redis::aio::ConnectionManager::new(client).await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };

    let _ = sqlx::query("DELETE FROM custom_filter_statuses WHERE custom_filter_id = $1")
        .bind(FILTER_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM custom_filters WHERE id = $1")
        .bind(FILTER_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id IN ($1, $2, $3)")
        .bind(STATUS_ID)
        .bind(SUSPENDED_STATUS_ID)
        .bind(UPDATED_STATUS_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id IN ($1, $2, $3)")
        .bind(OWNER_ID)
        .bind(AUTHOR_ID)
        .bind(SUSPENDED_AUTHOR_ID)
        .execute(&pool)
        .await;

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, suspended_at, created_at, updated_at) VALUES \
         ($1, 'filter-owner', NULL, NULL, now(), now()), \
         ($2, 'filter-author', NULL, NULL, now(), now()), \
         ($3, 'filter-suspended', NULL, now(), now(), now())",
    )
    .bind(OWNER_ID)
    .bind(AUTHOR_ID)
    .bind(SUSPENDED_AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) VALUES \
         ($1, $2, '', 0, now(), now()), \
         ($3, $4, '', 0, now(), now()), \
         ($5, $2, '', 0, now(), now())",
    )
    .bind(STATUS_ID)
    .bind(AUTHOR_ID)
    .bind(SUSPENDED_STATUS_ID)
    .bind(SUSPENDED_AUTHOR_ID)
    .bind(UPDATED_STATUS_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO custom_filters \
         (id, account_id, phrase, context, action, created_at, updated_at) \
         VALUES ($1, $2, '', '{}', 0, now(), now())",
    )
    .bind(FILTER_ID)
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();

    let created = CustomFilterStatus::create(&pool, &mut redis, FILTER_ID, STATUS_ID)
        .await
        .unwrap();
    assert_eq!(created.custom_filter_id, FILTER_ID);
    assert_eq!(created.status_id, STATUS_ID);

    let found = CustomFilterStatus::find_for_account(&pool, OWNER_ID, created.id)
        .await
        .unwrap();
    assert_eq!(found.id, created.id);

    let duplicate = CustomFilterStatus::create(&pool, &mut redis, FILTER_ID, STATUS_ID)
        .await
        .unwrap_err();
    assert!(matches!(
        duplicate,
        AppError::Validation(message) if message == "Status has already been taken"
    ));

    let inaccessible =
        CustomFilterStatus::create(&pool, &mut redis, FILTER_ID, SUSPENDED_STATUS_ID)
            .await
            .unwrap_err();
    assert!(matches!(
        inaccessible,
        AppError::Validation(message) if message == "Status is invalid"
    ));

    let updated = created
        .update(&pool, &mut redis, FILTER_ID, UPDATED_STATUS_ID)
        .await
        .unwrap();
    assert_eq!(updated.status_id, UPDATED_STATUS_ID);

    StatusFilterBatchAction::default()
        .save(&pool, &mut redis)
        .await
        .unwrap();
    StatusFilterBatchAction {
        current_account_id: Some(OWNER_ID),
        action_type: Some("remove".to_owned()),
        status_filter_ids: vec![updated.id],
        filter_id: Some(FILTER_ID),
    }
    .save(&pool, &mut redis)
    .await
    .unwrap();
    assert!(matches!(
        CustomFilterStatus::find_for_account(&pool, OWNER_ID, created.id).await,
        Err(AppError::NotFound)
    ));

    sqlx::query("DELETE FROM custom_filters WHERE id = $1")
        .bind(FILTER_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM statuses WHERE id IN ($1, $2, $3)")
        .bind(STATUS_ID)
        .bind(SUSPENDED_STATUS_ID)
        .bind(UPDATED_STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id IN ($1, $2, $3)")
        .bind(OWNER_ID)
        .bind(AUTHOR_ID)
        .bind(SUSPENDED_AUTHOR_ID)
        .execute(&pool)
        .await
        .unwrap();
}
