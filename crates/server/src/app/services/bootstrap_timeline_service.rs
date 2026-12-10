use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::follow_service;
use crate::app::workers;
use crate::config::MastodonConfig;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::user_role::Privilege;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    source: &AccountRow,
    root_url: Option<&str>,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    autofollow_inviter(pool, redis, config, source, root_url, ap_ctx).await?;
    notify_staff(pool, redis, source).await
}

async fn inviter_account_id(pool: &PgPool, source_account_id: i64) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT inviters.account_id FROM users \
         INNER JOIN invites ON invites.id = users.invite_id \
         INNER JOIN users AS inviters ON inviters.id = invites.user_id \
         WHERE users.account_id = $1 AND invites.autofollow",
    )
    .bind(source_account_id)
    .fetch_optional(pool)
    .await?)
}

async fn autofollow_inviter(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    source: &AccountRow,
    root_url: Option<&str>,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let Some(target_id) = inviter_account_id(pool, source.id).await? else {
        return Ok(());
    };

    let target = account::find(pool, target_id).await?;

    follow_service::call(
        pool,
        redis,
        config,
        source,
        Some(&target),
        &follow_service::Options {
            root_url: root_url.map(str::to_owned),
            ..follow_service::Options::default()
        },
        &|request| {
            crate::app::serializers::ap_hydrate::relation_payload(
                ap_ctx,
                source,
                &target,
                request.id,
                request.uri.clone(),
                crate::app::serializers::ap_serializer::follow,
            )
        },
    )
    .await?;

    Ok(())
}

async fn notify_staff(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
) -> AppResult<()> {
    let user_ids =
        crate::models::user::PersistedUser::those_who_can(pool, &[Privilege::ManageUsers]).await?;

    for user_id in user_ids {
        let (account_id,): (i64,) = sqlx::query_as("SELECT account_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;

        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(account_id),
                serde_json::json!(source.id),
                serde_json::json!("Account"),
                serde_json::json!("admin.sign_up"),
            ],
        )
        .await?;
    }

    Ok(())
}
