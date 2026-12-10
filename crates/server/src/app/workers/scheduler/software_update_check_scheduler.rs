use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::request::Environment;
use crate::app::services::software_update_check_service;
use crate::error::AppResult;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    software_update_url: &str,
    runtime_version: &str,
    date: &str,
    environment: &Environment,
) -> AppResult<()> {
    software_update_check_service::call(
        pool,
        redis,
        software_update_url,
        runtime_version,
        date,
        environment,
    )
    .await
}
