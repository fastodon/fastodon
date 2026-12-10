use redis::aio::ConnectionManager;
use sqlx::PgPool;

use super::delivery_worker::{self, Deliverer, Delivery};
use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::{ap_hydrate, ap_serializer};
use crate::app::services::unfollow_service;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    deliverer: Deliverer<'_>,
    delivery: Delivery<'_>,
    old_target_account_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let Some(source) = delivery_worker::deliver(pool, redis, deliverer, delivery, now).await?
    else {
        return Ok(());
    };
    let _ = unfollow_old_account(
        pool,
        redis,
        deliverer.renderer,
        &source,
        old_target_account_id,
    )
    .await;
    Ok(())
}

async fn unfollow_old_account(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    source: &AccountRow,
    old_target_account_id: i64,
) -> AppResult<()> {
    let old_target = account::find(pool, old_target_account_id).await?;
    let payload = |id,
                   serializer: fn(
        &ap_serializer::Ctx,
        &ap_serializer::Relation,
    ) -> ap_serializer::Doc| {
        ap_hydrate::relation_payload(&renderer.ctx, source, &old_target, id, None, serializer)
    };
    unfollow_service::call(
        pool,
        redis,
        source,
        &old_target,
        true,
        |id| payload(id, ap_serializer::undo_follow),
        |id| payload(id, ap_serializer::reject_follow),
    )
    .await?;
    Ok(())
}
