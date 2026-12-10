//! `MultiMergeIntoOwnHomeWorker`: after a user's `display_own_posts` or `display_own_boosts`
//! setting changes, removes the owner's statuses that are now hidden from their home feed and
//! merges in the ones now shown.

use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::feed_manager;
use crate::error::{AppError, AppResult};

/// `perform(account_id, old_post_settings, old_reblog_settings)`.
pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    old_post_setting: &Value,
    old_reblog_setting: &Value,
) -> AppResult<()> {
    // `Account.find`, rescuing `ActiveRecord::RecordNotFound`.
    if crate::models::account::find_id(pool, account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }
    // `account.user.settings` raises `NoMethodError` for an account without a user.
    let settings = crate::models::user_settings::UserSettings::load_for_account(pool, account_id)
        .await?
        .ok_or_else(|| AppError::Internal("undefined method 'settings' for nil".to_owned()))?;
    let setting = |key: &str| settings.get(key).ok().and_then(|value| value.as_bool());
    let (post_setting, reblog_setting) =
        (setting("display_own_posts"), setting("display_own_boosts"));
    let aggregate_reblogs =
        crate::models::user::aggregates_reblogs_for_account(pool, account_id).await?;

    if let Some(changes) = feed_manager::changed_setting_to(
        false,
        post_setting,
        reblog_setting,
        old_post_setting,
        old_reblog_setting,
    ) {
        feed_manager::unmerge_from_own_home(pool, redis, account_id, changes, aggregate_reblogs)
            .await?;
    }
    if let Some(changes) = feed_manager::changed_setting_to(
        true,
        post_setting,
        reblog_setting,
        old_post_setting,
        old_reblog_setting,
    ) {
        feed_manager::merge_into_own_home(pool, redis, account_id, changes, aggregate_reblogs)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::feed_manager::{changed_setting_to, OwnStatuses};
    use serde_json::{json, Value};

    #[test]
    fn changed_setting_to_reports_settings_that_now_read_the_value() {
        assert_eq!(
            changed_setting_to(true, Some(true), Some(true), &json!(false), &json!(false)),
            Some(OwnStatuses::Both)
        );
        assert_eq!(
            changed_setting_to(true, Some(true), Some(false), &json!(false), &json!(true)),
            Some(OwnStatuses::Posts)
        );
        assert_eq!(
            changed_setting_to(false, Some(true), Some(false), &json!(false), &json!(true)),
            Some(OwnStatuses::Boosts)
        );
        assert_eq!(
            changed_setting_to(true, Some(true), Some(true), &json!(true), &json!(true)),
            None
        );
        // A non-boolean argument never equals the current setting.
        assert_eq!(
            changed_setting_to(true, Some(true), Some(false), &Value::Null, &json!("false")),
            Some(OwnStatuses::Posts)
        );
    }
}
