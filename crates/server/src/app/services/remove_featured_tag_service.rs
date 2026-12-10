use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::create_featured_tag_service::build_payload;
pub use crate::app::services::create_featured_tag_service::PayloadContext;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::featured_tag::FeaturedTag;
use crate::models::tag::TagRow;

pub enum FeaturedTagOrTag<'a> {
    FeaturedTag(&'a FeaturedTag),
    Tag(&'a TagRow),
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    featured_tag_or_tag: FeaturedTagOrTag<'_>,
    context: &PayloadContext<'_>,
) -> AppResult<Option<FeaturedTag>> {
    if !account.is_local() {
        return Err(AppError::Internal("ArgumentError".to_owned()));
    }

    let featured_tag = match featured_tag_or_tag {
        FeaturedTagOrTag::FeaturedTag(featured_tag) => Some(featured_tag.clone()),
        FeaturedTagOrTag::Tag(tag) => FeaturedTag::find_by_pair(pool, account.id, tag.id).await?,
    };
    let Some(featured_tag) = featured_tag else {
        return Ok(None);
    };
    let tag = TagRow::find(pool, featured_tag.tag_id).await?;
    featured_tag.destroy(pool).await?;
    let payload = build_payload(pool, account, &featured_tag, &tag, context, false).await?;
    workers::perform_async(
        redis,
        workers::activitypub_account_raw_distribution(),
        vec![serde_json::json!(payload), serde_json::json!(account.id)],
    )
    .await?;
    Ok(Some(featured_tag))
}
