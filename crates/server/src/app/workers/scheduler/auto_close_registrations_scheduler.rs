use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Duration, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::config::Env;
use crate::models::user_role::Privilege;

pub const OPEN_REGISTRATIONS_MODERATOR_THRESHOLD_DAYS: i64 = 8;

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub env: &'a Env,
    pub settings: &'a crate::app::services::activitypub_context::Settings,
    pub now: DateTime<Utc>,
}

pub async fn perform(context: &mut Context<'_>) -> crate::error::AppResult<usize> {
    let allowlist = !is_blank(&crate::config::email_domains_lists::allowlist(context.env));
    if allowlist
        || context
            .env
            .get("DISABLE_AUTOMATIC_SWITCHING_TO_APPROVED_REGISTRATIONS")
            .is_some_and(|value| value == "true")
    {
        return Ok(0);
    }
    let registrations_mode = context
        .settings
        .read(context.pool, context.redis, "registrations_mode")
        .await?;
    if registrations_mode.as_str() != Some("open") {
        return Ok(0);
    }
    let moderators = crate::models::user::PersistedUser::those_who_can(
        context.pool,
        &[Privilege::ManageReports],
    )
    .await?;
    if !moderators.is_empty() {
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id=ANY($1) AND current_sign_in_at >= $2)",
        )
        .bind(&moderators)
        .bind(
            (context.now - Duration::days(OPEN_REGISTRATIONS_MODERATOR_THRESHOLD_DAYS)).naive_utc(),
        )
        .fetch_one(context.pool)
        .await?;
        if active {
            return Ok(0);
        }
    }
    crate::models::setting::write(
        context.pool,
        context.redis,
        &context.settings.prefix,
        "registrations_mode",
        &crate::vendor::psych::Value::Str("approved".to_owned()),
    )
    .await?;
    let recipients = crate::models::user::PersistedUser::those_who_can(
        context.pool,
        &[Privilege::ManageSettings],
    )
    .await?;
    let mut sent = 0;
    for user_id in recipients {
        let recipient: Option<(i64, Option<String>)> =
            sqlx::query_as("SELECT account_id,locale FROM users WHERE id=$1")
                .bind(user_id)
                .fetch_optional(context.pool)
                .await?;
        let Some((account_id, locale)) = recipient else {
            continue;
        };
        let locale = crate::models::user::normalize_locale(locale.as_deref())
            .unwrap_or_else(crate::models::user::mailer_locale);
        crate::app::workers::admin_mail_delivery::enqueue(
            context.redis,
            account_id,
            crate::app::workers::admin_mail_delivery::Action::AutoCloseRegistrations,
            &locale,
        )
        .await?;
        sent += 1;
    }
    Ok(sent)
}
