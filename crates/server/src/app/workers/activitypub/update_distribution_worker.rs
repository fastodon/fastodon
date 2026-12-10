use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;
use crate::models::account;

pub const DEBOUNCE_DELAY_SECONDS: i64 = 5;

pub async fn enqueue_debounced(
    redis: &mut ConnectionManager,
    account_id: i64,
) -> Result<Option<String>, redis::RedisError> {
    crate::app::workers::perform_in(
        redis,
        crate::app::workers::activitypub_update_distribution(),
        DEBOUNCE_DELAY_SECONDS as f64,
        vec![serde_json::json!(account_id)],
    )
    .await
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    account_id: i64,
    local_domain: &str,
    sign_with: Option<&serde_json::Value>,
) -> AppResult<()> {
    let Some(row) = account::find_by_id(pool, account_id).await? else {
        return Ok(());
    };

    let doc = ap_hydrate::update_actor(pool, redis, renderer, &row, local_domain).await?;
    let body = ap_hydrate::sign(pool, renderer, context, &doc, &row, true, sign_with).await?;
    let inboxes = crate::app::lib::account_reach_finder::find_inboxes(pool, row.id).await?;

    super::raw_distribution_worker::distribute(
        redis,
        &body,
        row.id,
        inboxes,
        &[],
        serde_json::json!({}),
    )
    .await
}
