use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;
use crate::models::account;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    quote_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let Some((doc, author)) =
        ap_hydrate::quote_request(pool, redis, renderer, quote_id, now).await?
    else {
        return Ok(());
    };
    let Some(record) = crate::models::quote::Quote::find(pool, quote_id).await? else {
        return Ok(());
    };

    let inboxes: Vec<String> = match record.quoted_account_id {
        Some(id) => account::find_by_id(pool, id)
            .await?
            .and_then(|row| Some(row.inbox_url).filter(|url| !url.is_empty()))
            .into_iter()
            .collect(),
        None => Vec::new(),
    };

    let body = ap_hydrate::sign(pool, renderer, context, &doc, &author, true, None).await?;
    super::raw_distribution_worker::distribute(
        redis,
        &body,
        author.id,
        inboxes,
        &[],
        serde_json::json!({}),
    )
    .await
}
