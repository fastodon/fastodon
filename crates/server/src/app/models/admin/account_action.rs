use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};
use crate::models::account_warning::Action;

pub const TYPES: [&str; 5] = ["none", "disable", "sensitive", "silence", "suspend"];

pub fn types_for_account(account_local: bool) -> Vec<&'static str> {
    if account_local {
        TYPES.to_vec()
    } else {
        TYPES
            .iter()
            .copied()
            .filter(|kind| *kind != "none" && *kind != "disable")
            .collect()
    }
}

pub fn disabled_types_for_account(
    suspended_locally: bool,
    silenced: bool,
) -> Option<Vec<&'static str>> {
    if suspended_locally {
        Some(vec!["silence", "suspend"])
    } else if silenced {
        Some(vec!["silence"])
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TypeBlank,
    TypeNotIncluded,
    CurrentAccountBlank,
    TargetAccountBlank,
}

pub const MODEL_NAME: &str = "admin/account_action";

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
            Self::TargetAccountBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "target_account",
                "blank",
            ),
        }
    }
}

pub fn validate(
    action_type: Option<&str>,
    current_account_id: Option<i64>,
    target_account_id: Option<i64>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    if action_type.is_none_or(is_blank) {
        errors.push(Error::TypeBlank);
    }
    if current_account_id.is_none() {
        errors.push(Error::CurrentAccountBlank);
    }
    if !action_type.is_some_and(|value| TYPES.contains(&value)) {
        errors.push(Error::TypeNotIncluded);
    }
    if target_account_id.is_none() {
        errors.push(Error::TargetAccountBlank);
    }
    errors
}

pub fn text_for_warning(preset_text: Option<&str>, text: Option<&str>) -> String {
    [preset_text, text]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn warning_action(action_type: &str) -> Action {
    match action_type {
        "disable" => Action::Disable,
        "sensitive" => Action::Sensitive,
        "silence" => Action::Silence,
        "suspend" => Action::Suspend,
        _ => Action::None,
    }
}

pub fn is_log_worthy(action_type: &str, warning_text: &str) -> bool {
    action_type == "none" && !is_blank(warning_text)
}

pub async fn status_ids(
    pool: &PgPool,
    report_id: Option<i64>,
    include_statuses: bool,
) -> AppResult<Vec<String>> {
    let Some(report_id) = report_id.filter(|_| include_statuses) else {
        return Ok(Vec::new());
    };
    let report = crate::models::report::Report::find(pool, report_id).await?;
    Ok(report.status_ids.iter().map(i64::to_string).collect())
}

pub async fn reports(
    pool: &PgPool,
    action_type: &str,
    report_id: Option<i64>,
    target_account_id: i64,
) -> AppResult<Vec<i64>> {
    if action_type == "none" {
        return Ok(report_id.into_iter().collect());
    }
    Ok(sqlx::query_scalar(
        "SELECT id FROM reports WHERE target_account_id = $1 AND action_taken_at IS NULL \
         ORDER BY id",
    )
    .bind(target_account_id)
    .fetch_all(pool)
    .await?)
}

pub async fn handle_type(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    action_type: &str,
    target_account: &mut crate::models::account::AccountRow,
    now: chrono::NaiveDateTime,
) -> AppResult<()> {
    match action_type {
        "disable" => {
            let user_id: Option<i64> =
                crate::models::user::id_for_account(pool, target_account.id).await?;
            if let Some(user_id) = user_id {
                let mut user = crate::models::user::PersistedUser::find(pool, user_id).await?;
                user.disable(pool, redis).await?;
            }
            Ok(())
        }
        "sensitive" => target_account.sensitize(pool, redis, now).await,
        "silence" => target_account.silence(pool, redis, now).await,
        "suspend" => {
            target_account
                .suspend(
                    pool,
                    redis,
                    now,
                    crate::models::account::SuspensionOrigin::Local,
                    false,
                )
                .await
        }
        _ => Ok(()),
    }
}

pub async fn process_reports(
    pool: &PgPool,
    report_ids: &[i64],
    current_account_id: i64,
) -> AppResult<()> {
    for report_id in report_ids {
        let report = crate::models::report::Report::find(pool, *report_id).await?;
        report.resolve(pool, current_account_id).await?;
    }
    Ok(())
}

pub async fn queue_suspension_worker(
    redis: &mut ConnectionManager,
    action_type: &str,
    target_account_id: i64,
) -> AppResult<Option<String>> {
    if action_type != "suspend" {
        return Ok(None);
    }
    Ok(crate::app::workers::perform_async(
        redis,
        crate::app::workers::admin_suspension(),
        vec![serde_json::Value::from(target_account_id)],
    )
    .await?)
}

pub async fn warning_preset_text(
    pool: &PgPool,
    warning_preset_id: Option<i64>,
) -> AppResult<Option<String>> {
    let Some(warning_preset_id) = warning_preset_id else {
        return Ok(None);
    };
    match crate::models::account_warning_preset::AccountWarningPreset::find(pool, warning_preset_id)
        .await
    {
        Ok(preset) => Ok(Some(preset.text)),
        Err(AppError::NotFound) => Err(AppError::NotFound),
        Err(error) => Err(error),
    }
}

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub actor: &'a crate::policies::Actor<'a>,
    pub current_account_id: i64,
    pub locale: &'a str,
    pub now: chrono::NaiveDateTime,
}

pub struct Attributes {
    pub action_type: String,
    pub text: Option<String>,
    pub report_id: Option<i64>,
    pub warning_preset_id: Option<i64>,
    pub send_email_notification: bool,
    pub include_statuses: bool,
    pub include_rule_violations: bool,
}

pub async fn save(
    context: &mut Context<'_>,
    attributes: &Attributes,
    target_account: &mut crate::models::account::AccountRow,
) -> AppResult<()> {
    // `validates :type, inclusion: { in: TYPES }`: `types_for_account` only narrows the form's
    // choices, so a remote account may still be warned.
    let errors = crate::models::admin_base_action::validate(
        Some(&attributes.action_type),
        Some(context.current_account_id),
        &TYPES,
    );
    if !errors.is_empty() {
        return Err(crate::app::lib::validation_error_formatter::validation(
            &errors.iter().map(|error| error.entry()).collect::<Vec<_>>(),
        ));
    }
    // `handle_disable!` runs `authorize(target_account.user, :disable?)`, which raises
    // `Pundit::NotDefinedError` for an account without a user.
    if attributes.action_type == "disable"
        && crate::models::user::id_for_account(context.pool, target_account.id)
            .await?
            .is_none()
    {
        return Err(AppError::Internal(
            "unable to find policy of nil for disable?".to_owned(),
        ));
    }

    let target_role =
        crate::models::admin_base_action::target_role(context.pool, target_account.id).await?;
    let record = crate::policies::Record {
        role: target_role.as_ref(),
        account_id: Some(target_account.id),
        instance_actor: target_account.is_instance_actor(),
        suspended_temporarily: target_account.suspended_at.is_some(),
        ..Default::default()
    };
    let permitted = match attributes.action_type.as_str() {
        "disable" => crate::policies::user::disable(context.actor, &record),
        "sensitive" => crate::policies::account::sensitive(context.actor, &record),
        "silence" => crate::policies::account::silence(context.actor, &record),
        "suspend" => crate::policies::account::suspend(context.actor, &record),
        _ => true,
    } && crate::policies::account::warn(context.actor, &record);
    if !permitted {
        return Err(AppError::NotPermitted);
    }

    let preset_text = warning_preset_text(context.pool, attributes.warning_preset_id).await?;
    let warning_text = text_for_warning(preset_text.as_deref(), attributes.text.as_deref());
    let status_ids = status_ids(
        context.pool,
        attributes.report_id,
        attributes.include_statuses,
    )
    .await?;
    let report_ids = reports(
        context.pool,
        &attributes.action_type,
        attributes.report_id,
        target_account.id,
    )
    .await?;
    if !report_ids.is_empty() && !crate::policies::report::update(context.actor) {
        return Err(AppError::NotPermitted);
    }

    handle_type(
        context.pool,
        context.redis,
        &attributes.action_type,
        target_account,
        context.now,
    )
    .await?;

    let warning = crate::models::admin_base_action::process_strike(
        context.pool,
        Some(context.current_account_id),
        target_account.id,
        attributes.report_id,
        warning_action(&attributes.action_type),
        Some(&warning_text),
        &status_ids,
        attributes.include_rule_violations,
    )
    .await?;

    if is_log_worthy(&attributes.action_type, &warning_text) {
        crate::app::controllers::concerns::accountable_concern::log_action(
            context.pool,
            context.current_account_id,
            "create",
            crate::models::admin_action_log::LogTarget {
                target_type: Some("AccountWarning".to_owned()),
                target_id: Some(warning.id),
                human_identifier: Some(warning.to_log_human_identifier(context.pool).await?),
                ..Default::default()
            },
        )
        .await?;
    }

    process_reports(context.pool, &report_ids, context.current_account_id).await?;

    let target_user_id: Option<i64> =
        crate::models::user::id_for_account(context.pool, target_account.id).await?;

    crate::models::admin_base_action::process_notification(
        context.redis,
        attributes.send_email_notification,
        target_account.is_local(),
        target_account.id,
        target_user_id,
        warning.id,
        context.locale,
    )
    .await?;

    queue_suspension_worker(context.redis, &attributes.action_type, target_account.id).await?;

    Ok(())
}
