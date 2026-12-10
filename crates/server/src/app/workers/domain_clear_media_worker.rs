use sqlx::PgPool;

use crate::app::services::clear_domain_media_service;
use crate::config::env::Env;
use crate::error::AppResult;
use crate::models::domain_block;
use crate::support::paperclip::attachment::Options;
use crate::support::paperclip::storage::Backend;

pub async fn perform(
    pool: &PgPool,
    domain_block_id: i64,
    options: &Options,
    backend: &Backend,
    env: &Env,
) -> AppResult<()> {
    let Some(record) = domain_block::find_by_id(pool, domain_block_id).await? else {
        return Ok(());
    };

    clear_domain_media_service::call(pool, &record.rule, options, backend, env).await
}
