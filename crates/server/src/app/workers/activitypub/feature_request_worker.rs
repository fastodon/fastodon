use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;
use crate::models::account;
use crate::models::collection_item::CollectionItem;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    collection_item_id: i64,
) -> AppResult<()> {
    let Some((doc, signer)) =
        ap_hydrate::feature_request(pool, renderer, collection_item_id).await?
    else {
        return Ok(());
    };
    let Ok(item) = CollectionItem::find(pool, collection_item_id).await else {
        return Ok(());
    };

    let inboxes: Vec<String> = match item.account_id {
        Some(id) => account::find_by_id(pool, id)
            .await?
            .map(|row| row.inbox_url)
            .into_iter()
            .collect(),
        None => Vec::new(),
    };

    let body = ap_hydrate::sign(pool, renderer, context, &doc, &signer, true, None).await?;
    super::raw_distribution_worker::distribute(
        redis,
        &body,
        signer.id,
        inboxes,
        &[],
        serde_json::json!({}),
    )
    .await
}
