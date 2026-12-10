use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::activitypub_context::Runtime;
use crate::app::services::follow_migration_service::{self, FollowMove, Payloads};
use crate::error::{AppError, AppResult};
use crate::models::account;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    runtime: &Runtime,
    follower_account_id: i64,
    old_target_account_id: i64,
    new_target_account_id: i64,
    bypass_locked: bool,
) -> AppResult<()> {
    let ap_ctx = &runtime.renderer.ctx;
    let root_url = ap_ctx.routes.root_url();
    let result = async {
        let follower = account::find(pool, follower_account_id).await?;
        let old_target = account::find(pool, old_target_account_id).await?;
        let new_target = account::find(pool, new_target_account_id).await?;
        let follow_request = |request: &crate::models::follow_request::FollowRequest| {
            crate::app::serializers::ap_hydrate::relation_payload(
                ap_ctx,
                &follower,
                &new_target,
                request.id,
                request.uri.clone(),
                crate::app::serializers::ap_serializer::follow,
            )
        };
        let undo_follow = |id| {
            crate::app::serializers::ap_hydrate::relation_payload(
                ap_ctx,
                &follower,
                &old_target,
                id,
                None,
                crate::app::serializers::ap_serializer::undo_follow,
            )
        };
        let reject_follow_from_unfollow = |id| {
            crate::app::serializers::ap_hydrate::relation_payload(
                ap_ctx,
                &follower,
                &old_target,
                id,
                None,
                crate::app::serializers::ap_serializer::reject_follow,
            )
        };
        let payloads = Payloads {
            migrated_follow_delivery: &follow_request,
            undo_follow: &undo_follow,
            reject_follow_from_unfollow: &reject_follow_from_unfollow,
        };
        follow_migration_service::call(
            pool,
            redis,
            &runtime.config,
            FollowMove {
                follower: &follower,
                old_target: &old_target,
                new_target: &new_target,
            },
            bypass_locked,
            Some(&root_url),
            &payloads,
        )
        .await?;
        Ok(())
    }
    .await;

    match result {
        Err(AppError::NotFound) | Err(AppError::NotPermitted) => Ok(()),
        other => other,
    }
}
