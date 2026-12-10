use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{self, Renderer};
use crate::app::serializers::ap_serializer::{self, Like};
use crate::app::services::unfavourite_service;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::status::StatusRow;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    account_id: i64,
    status_id: i64,
) -> AppResult<()> {
    let result = async {
        let account = account::find(pool, account_id).await?;
        let status = StatusRow::find(pool, status_id).await?;
        let author = account::find(pool, status.account_id).await?;
        unfavourite_service::call(pool, redis, &account, &status, |favourite| {
            let record = Like {
                id: favourite.id,
                account: inline_renderer::account_ref(&account),
                status: inline_renderer::status_ref(&status, &author, None),
            };
            crate::vendor::active_support_json::encode(&ap_serializer::render(
                &ap_serializer::undo_like(&renderer.ctx, &record),
            ))
        })
        .await?;
        Ok(())
    }
    .await;
    match result {
        Err(AppError::NotFound) => Ok(()),
        other => other,
    }
}
