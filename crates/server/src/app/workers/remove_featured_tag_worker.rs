use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::create_featured_tag_service::PayloadContext;
use crate::app::services::remove_featured_tag_service::{self, FeaturedTagOrTag};
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::featured_tag::FeaturedTag;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    featured_tag_id: i64,
    context: &PayloadContext<'_>,
) -> AppResult<()> {
    let result = async {
        let account = account::find(pool, account_id).await?;
        let featured_tag = FeaturedTag::find(pool, featured_tag_id).await?;
        remove_featured_tag_service::call(
            pool,
            redis,
            &account,
            FeaturedTagOrTag::FeaturedTag(&featured_tag),
            context,
        )
        .await?;
        Ok(())
    }
    .await;
    match result {
        Err(AppError::NotFound) => Ok(()),
        other => other,
    }
}
