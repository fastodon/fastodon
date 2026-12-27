//! `Scheduler::ModerationListSynchronizationScheduler`: syncs the moderation subscriptions,
//! processes their advisories and mails the staff about new suggestions.

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::request::Environment;
use crate::error::AppResult;
use crate::models::moderation_subscription::ModerationSubscription;
use crate::models::user_role::Privilege;

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub environment: &'a Environment,
    /// `Mastodon::Feature.moderation_subscriptions_enabled?`
    pub enabled: bool,
    pub limited_federation_mode: bool,
}

pub async fn perform(context: &Context<'_>, redis: &mut ConnectionManager) -> AppResult<()> {
    if !context.enabled {
        return Ok(());
    }
    if !update_lists(context).await? {
        return Ok(());
    }

    crate::app::services::process_moderation_lists_service::call(
        context.pool,
        redis,
        context.limited_federation_mode,
    )
    .await?;

    mail_suggestions(context.pool, redis).await
}

/// `ModerationSubscription.all.map { sync }.any?`: every list is synced.
async fn update_lists(context: &Context<'_>) -> AppResult<bool> {
    let mut any = false;
    for subscription in ModerationSubscription::all(context.pool).await? {
        any |= crate::app::services::moderation_subscription_sync_service::call(
            context.pool,
            &subscription,
            context.environment,
        )
        .await?;
    }
    Ok(any)
}

async fn mail_suggestions(pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
    if !crate::models::moderation_suggestion::any_new(pool).await? {
        return Ok(());
    }

    let staff = crate::models::user::PersistedUser::those_who_can_with_accounts(
        pool,
        &[Privilege::ManageFederation],
    )
    .await?;
    for (user_id, account_id) in staff {
        let settings =
            crate::models::user_settings::UserSettings::load_for_user(pool, user_id).await?;
        let wanted = settings
            .get("notification_emails.moderation_suggestions")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        if !wanted {
            continue;
        }
        crate::app::workers::admin_mail_delivery::enqueue(
            redis,
            account_id,
            crate::app::workers::admin_mail_delivery::Action::NewModerationSuggestions,
            &crate::models::user::mailer_locale(),
        )
        .await?;
    }

    crate::models::moderation_suggestion::mark_new_as_mailed(pool).await
}
