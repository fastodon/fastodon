use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;
use crate::models::account;
use crate::models::status::{StatusRow, Visibility};

pub const MAX_FOLLOWERS_FOR_SYNCHRONIZATION: i64 = 25_000;

pub async fn options(pool: &PgPool, row: &StatusRow) -> AppResult<serde_json::Value> {
    let private = row
        .decision()
        .visibility
        .is_some_and(|visibility| visibility == Visibility::Private);
    let followers_count: i64 =
        sqlx::query_scalar("SELECT followers_count FROM account_stats WHERE account_id = $1")
            .bind(row.account_id)
            .fetch_optional(pool)
            .await?
            .unwrap_or(0);

    Ok(serde_json::json!({
        "synchronize_followers": private && followers_count < MAX_FOLLOWERS_FOR_SYNCHRONIZATION,
    }))
}

pub async fn payload(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    row: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<String> {
    let author = account::find(pool, row.account_id).await?;
    let doc = if row.reblog_of_id.is_some() {
        ap_hydrate::announce_note(pool, redis, renderer, row, now).await?
    } else {
        ap_hydrate::create_note(pool, redis, renderer, row, now).await?
    };
    ap_hydrate::sign(pool, renderer, context, &doc, &author, true, None).await
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    status_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let Some(row) = StatusRow::find_by_id(pool, status_id).await? else {
        return Ok(());
    };

    let body = payload(pool, redis, renderer, context, &row, now).await?;
    let inboxes = crate::app::lib::status_reach_finder::find_inboxes(pool, row.id, false).await?;

    super::raw_distribution_worker::distribute(
        redis,
        &body,
        row.account_id,
        inboxes,
        &[],
        options(pool, &row).await?,
    )
    .await
}
