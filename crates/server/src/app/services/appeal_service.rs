use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account_warning::AccountWarning;
use crate::models::appeal::Appeal;
use crate::models::user_role::Privilege;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    strike: &AccountWarning,
    text: &str,
) -> AppResult<Appeal> {
    let target_account_id = strike.target_account_id.ok_or_else(|| {
        crate::app::lib::validation_error_formatter::validation(&[
            crate::app::lib::validation_error_formatter::Entry::new(
                crate::models::account_warning::MODEL_NAME,
                "target_account",
                "required",
            ),
        ])
    })?;
    let appeal = Appeal::create(pool, target_account_id, strike.id, text).await?;
    notify_staff(pool, redis, &appeal).await?;
    Ok(appeal)
}

async fn notify_staff(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    appeal: &Appeal,
) -> AppResult<()> {
    let user_ids =
        crate::models::user::PersistedUser::those_who_can(pool, &[Privilege::ManageAppeals])
            .await?;

    for user_id in user_ids {
        let (account_id,): (i64,) = sqlx::query_as("SELECT account_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;

        let settings = crate::models::concerns::user::has_settings::HasSettings::load(
            pool,
            user_id,
            &crate::models::user::mailer_locale(),
        )
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

        if !settings.allows_appeal_emails() {
            continue;
        }

        workers::admin_mail_delivery::enqueue(
            redis,
            account_id,
            workers::admin_mail_delivery::Action::NewAppeal {
                appeal_id: appeal.id,
            },
            &crate::models::user::mailer_locale(),
        )
        .await?;
    }

    Ok(())
}
