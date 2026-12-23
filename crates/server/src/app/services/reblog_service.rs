use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::status::{NewStatus, StatusRow, Visibility};
use crate::policies::status_policy::StatusPolicyFacts;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub visibility: Option<String>,
    pub with_rate_limit: bool,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    reblogged_status: &StatusRow,
    options: &Options,
) -> AppResult<StatusRow> {
    let reblogged_status = match reblogged_status.reblog_of_id {
        Some(reblog_of_id) => StatusRow::find(pool, reblog_of_id).await?,
        None => reblogged_status.clone(),
    };

    let facts = StatusPolicyFacts::load(pool, reblogged_status.id, Some(account.id)).await?;
    if !facts.reblog() {
        return Err(AppError::NotPermitted);
    }

    if let Some(existing) = existing_reblog(pool, account.id, reblogged_status.id).await? {
        return Ok(existing);
    }

    let visibility = if reblogged_status.is_hidden() {
        Some(reblogged_status.visibility)
    } else {
        match &options.visibility {
            Some(name) => Some(
                Visibility::from_name(name)
                    .ok_or_else(|| AppError::Validation("Visibility is invalid".to_owned()))?
                    .as_i32(),
            ),
            None => default_privacy(pool, account.id).await?,
        }
    };
    let visibility = visibility.unwrap_or(reblogged_status.visibility);

    let reblog = StatusRow::create(
        pool,
        redis,
        NewStatus {
            account_id: account.id,
            text: String::new(),
            spoiler_text: String::new(),
            visibility,
            sensitive: false,
            language: None,
            in_reply_to_id: None,
            reblog_of_id: Some(reblogged_status.id),
            uri: None,
            url: None,
            application_id: None,
            poll_id: None,
            ordered_media_attachment_ids: None,
            with_quote: false,
            quote_approval_policy: 0,
            created_at: None,
            override_timestamps: false,
            rate_limit: options.with_rate_limit,
        },
    )
    .await?;
    reblog.trigger_create_webhooks(redis).await?;

    crate::models::trends::register(pool, redis, &reblog, chrono::Utc::now()).await?;

    workers::perform_async(
        redis,
        workers::distribution(),
        vec![serde_json::json!(reblog.id)],
    )
    .await?;
    workers::perform_async(
        redis,
        workers::activitypub_distribution(),
        vec![serde_json::json!(reblog.id)],
    )
    .await?;

    let author = crate::models::account::find(pool, reblogged_status.account_id).await?;
    if author.is_local() {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(author.id),
                serde_json::json!(reblog.id),
                serde_json::json!("Status"),
                serde_json::json!("reblog"),
            ],
        )
        .await?;
    }

    crate::app::lib::activity_tracker::increment(redis, "activity:interactions").await?;

    Ok(reblog)
}

async fn existing_reblog(
    pool: &PgPool,
    account_id: i64,
    reblog_of_id: i64,
) -> AppResult<Option<StatusRow>> {
    Ok(sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM statuses WHERE deleted_at IS NULL AND account_id = $1 \
         AND reblog_of_id = $2 ORDER BY id DESC LIMIT 1",
        crate::models::status::COLUMNS
    )))
    .bind(account_id)
    .bind(reblog_of_id)
    .fetch_optional(pool)
    .await?)
}

async fn default_privacy(pool: &PgPool, account_id: i64) -> AppResult<Option<i32>> {
    let user_id: Option<i64> = crate::models::user::id_for_account(pool, account_id).await?;

    let Some(user_id) = user_id else {
        return Ok(None);
    };

    let settings = crate::models::concerns::user::has_settings::HasSettings::load(
        pool,
        user_id,
        &crate::models::user::mailer_locale(),
    )
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;

    Visibility::from_name(&settings.setting_default_privacy())
        .map(|visibility| Some(visibility.as_i32()))
        .ok_or_else(|| AppError::Validation("Visibility is invalid".to_owned()))
}
