use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::favourite::Favourite;
use crate::models::status::StatusRow;
use crate::models::trends;

pub const INTERACTIONS_KEY: &str = "activity:interactions";

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    status: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
    ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<Favourite> {
    if let Some(existing) = Favourite::find_by_pair(pool, account.id, status.id).await? {
        return Ok(existing);
    }

    let favourite = Favourite::create(pool, redis, account.id, status.id).await?;

    trends::statuses::register(pool, redis, status, now).await?;

    let author = account::find(pool, status.account_id).await?;
    if author.is_local() {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(status.account_id),
                serde_json::json!(favourite.id),
                serde_json::json!("Favourite"),
                serde_json::json!("favourite"),
            ],
        )
        .await?;
    } else if crate::app::services::unblock_service::delivers_to(&author) {
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(like_payload(
                    ctx,
                    crate::app::serializers::ap_serializer::like,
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

    crate::app::lib::activity_tracker::increment(redis, INTERACTIONS_KEY).await?;

    Ok(favourite)
}

/// `serialize_payload(favourite, LikeSerializer | UndoLikeSerializer).to_json`.
pub fn like_payload(
    ctx: &crate::app::serializers::ap_serializer::Ctx,
    serializer: fn(
        &crate::app::serializers::ap_serializer::Ctx,
        &crate::app::serializers::ap_serializer::Like,
    ) -> crate::app::serializers::ap_serializer::Doc,
    favourite: &Favourite,
    account: &AccountRow,
    status: &StatusRow,
    author: &AccountRow,
) -> String {
    let record = crate::app::serializers::ap_serializer::Like {
        id: favourite.id,
        account: crate::app::lib::inline_renderer::account_ref(account),
        status: crate::app::lib::inline_renderer::status_ref(status, author, None),
    };
    crate::vendor::active_support_json::encode(&crate::app::serializers::ap_serializer::render(
        &serializer(ctx, &record),
    ))
}
