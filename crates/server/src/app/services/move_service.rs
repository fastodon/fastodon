use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;

pub struct Migration {
    pub id: i64,
    pub account_id: i64,
    pub target_account_id: i64,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    migration: &Migration,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE accounts SET moved_to_account_id = $2, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(migration.account_id)
    .bind(migration.target_account_id)
    .execute(pool)
    .await?;

    crate::support::chewy::strategy::mastodon::update(
        redis,
        crate::config::chewy::enabled_from_process(),
        crate::app::chewy::Index::Accounts,
        &[migration.account_id],
    )
    .await?;

    workers::perform_async(
        redis,
        workers::move_worker(),
        vec![
            serde_json::json!(migration.account_id),
            serde_json::json!(migration.target_account_id),
        ],
    )
    .await?;

    workers::perform_async(
        redis,
        workers::activitypub_update_distribution(),
        vec![serde_json::json!(migration.account_id)],
    )
    .await?;

    workers::perform_async(
        redis,
        workers::activitypub_move_distribution(),
        vec![serde_json::json!(migration.id)],
    )
    .await?;

    Ok(())
}
