use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::unblock_service::delivers_to;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};
use crate::models::favourite::Favourite;
use crate::models::status::StatusRow;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    status: &StatusRow,
    ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<Favourite> {
    let favourite = Favourite::find_by_pair(pool, account.id, status.id)
        .await?
        .ok_or(AppError::NotFound)?;

    favourite.destroy(pool, redis, false).await?;

    let author = account::find(pool, status.account_id).await?;
    if delivers_to(&author) {
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(crate::app::services::favourite_service::like_payload(
                    ctx,
                    crate::app::serializers::ap_serializer::undo_like,
                    &favourite,
                    account,
                    status,
                    &author,
                )),
                serde_json::json!(favourite.account_id),
                serde_json::json!(author.inbox_url),
            ],
        )
        .await?;
    }

    Ok(favourite)
}
