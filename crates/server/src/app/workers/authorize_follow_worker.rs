use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::services::authorize_follow_service::{self, Options};
use crate::error::{AppError, AppResult};
use crate::models::account;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    source_account_id: i64,
    target_account_id: i64,
) -> AppResult<()> {
    let result = async {
        let source = account::find(pool, source_account_id).await?;
        let target = account::find(pool, target_account_id).await?;
        authorize_follow_service::call(
            pool,
            redis,
            &source,
            &target,
            &Options::default(),
            &renderer.ctx,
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
