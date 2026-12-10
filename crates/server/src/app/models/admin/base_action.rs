use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::account_warning::{AccountWarning, Action};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TypeBlank,
    TypeNotIncluded,
    CurrentAccountBlank,
}

pub const MODEL_NAME: &str = "admin/base_action";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::TypeBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "type", "blank")
            }
            Self::TypeNotIncluded => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "type",
                "inclusion",
            ),
            Self::CurrentAccountBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "current_account",
                "blank",
            ),
        }
    }
}

pub fn validate(
    action_type: Option<&str>,
    current_account_id: Option<i64>,
    types: &[&str],
) -> Vec<Error> {
    let mut errors = Vec::new();
    if crate::vendor::ruby_string::is_nil_or_blank(action_type) {
        errors.push(Error::TypeBlank);
    }
    if current_account_id.is_none() {
        errors.push(Error::CurrentAccountBlank);
    }
    if !action_type.is_some_and(|value| types.contains(&value)) {
        errors.push(Error::TypeNotIncluded);
    }
    errors
}

pub fn is_send_email_notification_default() -> bool {
    true
}

pub fn is_warnable(send_email_notification: bool, target_account_local: bool) -> bool {
    send_email_notification && target_account_local
}

pub async fn target_role(
    pool: &PgPool,
    account_id: i64,
) -> AppResult<Option<crate::models::user_role::UserRole>> {
    let role_id: Option<i64> =
        sqlx::query_scalar("SELECT role_id FROM users WHERE account_id = $1")
            .bind(account_id)
            .fetch_optional(pool)
            .await?
            .flatten();
    match role_id {
        Some(id) => Ok(Some(
            crate::models::user_role::UserRoleRow::find(pool, id)
                .await?
                .as_role(),
        )),
        None => Ok(None),
    }
}

pub async fn report(
    pool: &PgPool,
    report_id: Option<i64>,
) -> AppResult<Option<crate::models::report::Report>> {
    let Some(report_id) = report_id else {
        return Ok(None);
    };
    crate::models::report::Report::find(pool, report_id)
        .await
        .map(Some)
}

pub async fn process_strike(
    pool: &PgPool,
    current_account_id: Option<i64>,
    target_account_id: i64,
    report_id: Option<i64>,
    action: Action,
    text: Option<&str>,
    status_ids: &[String],
    include_rule_violations: bool,
) -> AppResult<AccountWarning> {
    AccountWarning::create(
        pool,
        current_account_id,
        target_account_id,
        action,
        text,
        status_ids,
        report_id,
        include_rule_violations,
    )
    .await
}

pub async fn process_notification(
    redis: &mut ConnectionManager,
    send_email_notification: bool,
    target_account_local: bool,
    target_account_id: i64,
    target_user_id: Option<i64>,
    warning_id: i64,
    locale: &str,
) -> AppResult<()> {
    if !is_warnable(send_email_notification, target_account_local) {
        return Ok(());
    }

    if let Some(user_id) = target_user_id {
        crate::app::workers::user_mail_delivery::enqueue(
            redis,
            user_id,
            crate::app::workers::user_mail_delivery::Action::Warning { warning_id },
            locale,
            None,
        )
        .await?;
    }

    crate::app::workers::perform_async(
        redis,
        crate::app::workers::local_notification(),
        vec![
            serde_json::Value::from(target_account_id),
            serde_json::Value::from(warning_id),
            serde_json::Value::from("AccountWarning"),
            serde_json::Value::from("moderation_warning"),
        ],
    )
    .await?;

    Ok(())
}
