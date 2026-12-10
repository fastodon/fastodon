use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::request::{Environment, PreparedRequest};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::software_deprecation::{
    SoftwareDeprecation, OUT_OF_SUPPORT_WARNING, THREE_MONTHS_WARNING, TWO_WEEKS_WARNING,
};
use crate::models::software_update::{SoftwareUpdate, UpdateType};
use crate::models::user_role::Privilege;
use crate::support::version::GemVersion;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    software_update_url: &str,
    runtime_version: &str,
    date: &str,
    environment: &Environment,
) -> AppResult<()> {
    clean_outdated_updates(pool, runtime_version).await?;
    let branch = SoftwareDeprecation::current_branch(runtime_version);
    SoftwareDeprecation::clear_irrelevant(pool, &branch).await?;

    if !SoftwareUpdate::check_enabled(software_update_url) {
        return Ok(());
    }

    let notices = {
        let software_update_url = software_update_url.to_owned();
        let runtime_version = runtime_version.to_owned();
        let date = date.to_owned();
        let environment = environment.clone();
        crate::app::lib::request::detached(move || {
            fetch_update_notices(&software_update_url, &runtime_version, &date, &environment)
        })
        .await
    };
    process_update_notices(
        pool,
        redis,
        notices
            .as_ref()
            .and_then(|notices| notices.get("updatesAvailable")),
    )
    .await?;
    process_deprecation_notice(
        pool,
        redis,
        notices
            .as_ref()
            .and_then(|notices| notices.get("currentVersion")),
        &branch,
    )
    .await
}

async fn clean_outdated_updates(pool: &PgPool, runtime_version: &str) -> AppResult<()> {
    let current = GemVersion::parse(runtime_version);

    for update in SoftwareUpdate::all(pool).await? {
        if update.outdated(&current) {
            update.destroy(pool).await?;
        }
    }

    Ok(())
}

pub fn checker_version(version: &str) -> &str {
    version.split('+').next().unwrap_or(version)
}

fn fetch_update_notices(
    software_update_url: &str,
    runtime_version: &str,
    date: &str,
    environment: &Environment,
) -> Option<Value> {
    let url = format!(
        "{software_update_url}?version={}",
        checker_version(runtime_version)
    );
    let mut request = PreparedRequest::new("get", &url, date, None, environment).ok()?;
    request.add_headers("Accept", "application/json");
    request.add_headers("User-Agent", "Mastodon update checker");

    let mut response = request.perform(None).ok()?;
    if response.code != 200 {
        return None;
    }

    let body = response
        .body_with_limit(crate::app::lib::request::DEFAULT_BODY_LIMIT)
        .ok()?;
    serde_json::from_slice(&body).ok()
}

async fn process_update_notices(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    notices: Option<&Value>,
) -> AppResult<()> {
    let Some(available) = notices.filter(|value| !value.is_null()) else {
        return Ok(());
    };

    let Some(available) = available.as_array() else {
        return Ok(());
    };

    let versions: Vec<String> = available
        .iter()
        .map(|notice| {
            notice
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect();

    sqlx::query("DELETE FROM software_updates WHERE NOT (version = ANY($1))")
        .bind(&versions)
        .execute(pool)
        .await?;

    if available.is_empty() {
        return Ok(());
    }

    let known: Vec<String> =
        sqlx::query_scalar("SELECT version FROM software_updates WHERE version = ANY($1)")
            .bind(&versions)
            .fetch_all(pool)
            .await?;

    let mut created = Vec::new();
    for notice in available {
        let version = notice
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let kind = notice
            .get("type")
            .and_then(Value::as_str)
            .and_then(UpdateType::from_name)
            .ok_or_else(|| AppError::Validation("Type is invalid".to_owned()))?;

        let end_of_support = notice
            .get("endOfSupport")
            .and_then(Value::as_str)
            .and_then(|value| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok());
        let update = sqlx::query_as::<_, SoftwareUpdate>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO software_updates \
             (release_notes, type, urgent, version, end_of_support, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, (now() AT TIME ZONE 'UTC'), \
                     (now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (version) DO UPDATE SET release_notes = EXCLUDED.release_notes, \
               type = EXCLUDED.type, urgent = EXCLUDED.urgent, \
               end_of_support = EXCLUDED.end_of_support, updated_at = (now() AT TIME ZONE 'UTC') \
             RETURNING {}",
            crate::models::software_update::COLUMNS
        )))
        .bind(
            notice
                .get("releaseNotes")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .bind(kind as i32)
        .bind(
            notice
                .get("urgent")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )
        .bind(version)
        .bind(end_of_support)
        .fetch_one(pool)
        .await?;
        if !known.iter().any(|seen| seen == version) {
            created.push(update);
        }
    }

    if created.is_empty() {
        return Ok(());
    }

    notify_devops(pool, redis, &created).await
}

async fn process_deprecation_notice(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    current_version: Option<&Value>,
    branch: &str,
) -> AppResult<()> {
    let Some(end_of_support) = current_version
        .and_then(|notice| notice.get("endOfSupport"))
        .and_then(Value::as_str)
        .and_then(|value| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
    else {
        return Ok(());
    };
    let deprecation = SoftwareDeprecation::upsert(pool, branch, end_of_support).await?;
    let today = chrono::Utc::now().date_naive();
    let warning = if end_of_support < today {
        Some((
            OUT_OF_SUPPORT_WARNING,
            workers::admin_mail_delivery::Action::EndOfSupportOutOfSupportWarning,
        ))
    } else if end_of_support < today + chrono::Duration::weeks(2) {
        Some((
            TWO_WEEKS_WARNING,
            workers::admin_mail_delivery::Action::EndOfSupportTwoWeeksWarning,
        ))
    } else if end_of_support
        < today
            .checked_add_months(chrono::Months::new(3))
            .unwrap_or(chrono::NaiveDate::MAX)
    {
        Some((
            THREE_MONTHS_WARNING,
            workers::admin_mail_delivery::Action::EndOfSupportThreeMonthsWarning,
        ))
    } else {
        None
    };
    let Some((warning, action)) = warning else {
        return Ok(());
    };
    if deprecation.warning_issued == warning {
        return Ok(());
    }
    let user_ids =
        crate::models::user::PersistedUser::those_who_can(pool, &[Privilege::ViewDevops]).await?;
    for user_id in user_ids {
        let account_id: i64 = sqlx::query_scalar("SELECT account_id FROM users WHERE id = $1")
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
        let enabled = settings
            .settings
            .get("notification_emails.end_of_support")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if enabled {
            workers::admin_mail_delivery::enqueue(
                redis,
                account_id,
                action.clone(),
                &crate::models::user::mailer_locale(),
            )
            .await?;
        }
    }
    SoftwareDeprecation::mark_warning(pool, deprecation.id, warning).await
}

fn should_notify_user(setting: Option<&str>, urgent_version: bool, patch_version: bool) -> bool {
    match setting {
        Some("none") => false,
        Some("critical") => urgent_version,
        Some("patch") => urgent_version || patch_version,
        Some("all") => true,
        _ => false,
    }
}

async fn notify_devops(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    new_updates: &[SoftwareUpdate],
) -> AppResult<()> {
    let has_new_urgent_version = new_updates.iter().any(|update| update.urgent);
    let has_new_patch_version = new_updates
        .iter()
        .any(|update| UpdateType::from_i32(update.kind) == Some(UpdateType::Patch));

    let user_ids =
        crate::models::user::PersistedUser::those_who_can(pool, &[Privilege::ViewDevops]).await?;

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

        let setting = settings.s("notification_emails.software_updates");
        if !should_notify_user(
            setting.as_deref(),
            has_new_urgent_version,
            has_new_patch_version,
        ) {
            continue;
        }

        let action = if has_new_urgent_version {
            workers::admin_mail_delivery::Action::NewCriticalSoftwareUpdates
        } else {
            workers::admin_mail_delivery::Action::NewSoftwareUpdates
        };

        workers::admin_mail_delivery::enqueue(
            redis,
            account_id,
            action,
            &crate::models::user::mailer_locale(),
        )
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checker_drops_build_metadata() {
        assert_eq!(checker_version("4.6.3+glitch"), "4.6.3");
        assert_eq!(checker_version("4.6.3"), "4.6.3");
        assert_eq!(checker_version("4.6.3-beta1+x"), "4.6.3-beta1");
    }

    #[test]
    fn the_email_setting_gates_by_severity() {
        assert!(!should_notify_user(Some("none"), true, true));
        assert!(should_notify_user(Some("critical"), true, false));
        assert!(!should_notify_user(Some("critical"), false, true));
        assert!(should_notify_user(Some("patch"), false, true));
        assert!(!should_notify_user(Some("patch"), false, false));
        assert!(should_notify_user(Some("all"), false, false));
        assert!(!should_notify_user(None, true, true));
    }
}
