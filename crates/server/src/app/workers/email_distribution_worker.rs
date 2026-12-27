use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::StatusRow;
use crate::models::user_role::Privilege;

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub configured: bool,
    pub settings: &'a crate::app::services::activitypub_context::Settings,
}

pub async fn perform(context: &mut Context<'_>, account_id: i64) -> AppResult<()> {
    if !context.configured {
        return Ok(());
    }
    let enabled = context
        .settings
        .read(context.pool, context.redis, "email_subscriptions")
        .await?;
    if enabled != crate::vendor::psych::Value::Bool(true) {
        return Ok(());
    }
    if crate::models::account::find_by_id(context.pool, account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }
    let Some(user_id) = crate::models::user::id_for_account(context.pool, account_id).await? else {
        return Ok(());
    };
    let user = crate::models::user::PersistedUser::find(context.pool, user_id).await?;
    let role = user.role(context.pool).await?;
    let everyone = crate::models::user_role::UserRoleRow::everyone(context.pool).await?;
    if !role
        .as_role()
        .has(Privilege::ManageEmailSubscriptions, everyone.permissions)
    {
        return Ok(());
    }
    if !user
        .settings(context.pool, "en")
        .await
        .map_err(|error| crate::error::AppError::Internal(error.to_string()))?
        .email_subscriptions_enabled()
    {
        return Ok(());
    }
    let status_ids = drain_status_ids(context.redis, account_id).await?;
    if status_ids.is_empty() {
        return Ok(());
    }
    let subscriptions =
        crate::models::email_subscription::EmailSubscription::confirmed_for_account(
            context.pool,
            account_id,
        )
        .await?;
    if subscriptions.is_empty() {
        return Ok(());
    }
    let statuses = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM statuses WHERE deleted_at IS NULL AND id=ANY($1) AND reply=FALSE \
         AND reblog_of_id IS NULL AND visibility=$2 ORDER BY id DESC",
        crate::models::status::COLUMNS
    )))
    .bind(&status_ids)
    .bind(crate::models::status::Visibility::Public.as_i32())
    .fetch_all(context.pool)
    .await?;
    if statuses.is_empty() {
        return Ok(());
    }
    let status_ids: Vec<i64> = statuses.into_iter().map(|status| status.id).collect();
    for subscription in subscriptions {
        super::mail_delivery_job::enqueue(
            context.redis,
            &super::mail_delivery_job::Payload::EmailSubscriptionNotification {
                subscription_id: subscription.id,
                status_ids: status_ids.clone(),
                locale: if subscription.locale.is_empty() {
                    "en".to_owned()
                } else {
                    subscription.locale
                },
            },
            None,
        )
        .await?;
    }
    Ok(())
}

static DRAIN: std::sync::LazyLock<redis::Script> = std::sync::LazyLock::new(|| {
    redis::Script::new("local values = redis.call('SMEMBERS', KEYS[1])\nif #values > 0 then redis.call('DEL', KEYS[1]) end\nreturn values")
});

async fn drain_status_ids(redis: &mut ConnectionManager, account_id: i64) -> AppResult<Vec<i64>> {
    let key = format!("email_subscriptions:{account_id}:next_batch");
    Ok(DRAIN.key(key).invoke_async(redis).await?)
}
