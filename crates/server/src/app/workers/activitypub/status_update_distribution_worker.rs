use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;
use crate::models::account;
use crate::models::status::StatusRow;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    status_id: i64,
    updated_at: Option<chrono::NaiveDateTime>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let Some(row) = StatusRow::find_by_id(pool, status_id).await? else {
        return Ok(());
    };
    let author = account::find(pool, row.account_id).await?;

    let doc = ap_hydrate::update_note(pool, redis, renderer, &row, updated_at, now).await?;
    let body = ap_hydrate::sign(pool, renderer, context, &doc, &author, true, None).await?;
    let inboxes = crate::app::lib::status_reach_finder::find_inboxes(pool, row.id, false).await?;

    super::raw_distribution_worker::distribute(
        redis,
        &body,
        row.account_id,
        inboxes,
        &[],
        super::distribution_worker::options(pool, &row).await?,
    )
    .await
}
