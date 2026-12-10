use crate::vendor::ruby_json::truthy;
use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::post_status_service::{self, Options, PollOptions};
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;
use crate::models::scheduled_status::ScheduledStatus;

pub fn options_from_params(params: Option<&Value>) -> Options {
    let Some(params) = params.and_then(Value::as_object) else {
        return Options::default();
    };
    let text = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_owned);
    let id = |key: &str| params.get(key).and_then(id_value);
    let flag = |key: &str| params.get(key).map(truthy);

    Options {
        text: text("text"),
        thread_id: id("in_reply_to_id"),
        quoted_status_id: id("quoted_status_id"),
        quote_approval_policy: params
            .get("quote_approval_policy")
            .and_then(id_value)
            .and_then(|value| i32::try_from(value).ok()),
        sensitive: flag("sensitive"),
        visibility: text("visibility"),
        spoiler_text: text("spoiler_text"),
        language: text("language"),
        scheduled_at: None,
        poll: poll_options(params.get("poll")),
        media_ids: params.get("media_ids").and_then(|value| {
            value.as_array().map(|items| {
                items
                    .iter()
                    .map(|item| match item {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .collect()
            })
        }),
        application_id: id("application_id"),
        idempotency: text("idempotency"),
        with_rate_limit: false,
        allowed_mentions: None,
    }
}

fn poll_options(value: Option<&Value>) -> Option<PollOptions> {
    let poll = value?.as_object()?;
    Some(PollOptions {
        options: poll
            .get("options")?
            .as_array()?
            .iter()
            .map(|option| match option {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect(),
        expires_in: poll.get("expires_in").and_then(id_value),
        multiple: poll.get("multiple").map(truthy).unwrap_or(false),
        hide_totals: poll.get("hide_totals").map(truthy).unwrap_or(false),
    })
}

fn id_value(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.parse::<i64>().ok(),
        _ => None,
    }
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    scheduled_status_id: i64,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let scheduled_status = match ScheduledStatus::find(context.pool, scheduled_status_id).await {
        Ok(found) => found,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    scheduled_status.destroy(context.pool).await?;

    let account = account::find(context.pool, scheduled_status.account_id).await?;
    if user_disabled(context.pool, account.id).await? {
        return Ok(());
    }

    let options = options_from_params(scheduled_status.params.as_ref());
    if !referenced_records_exist(context.pool, &options).await? {
        return Ok(());
    }

    match post_status_service::call(verifier, context, storage, &account, &options, signer).await {
        Ok(_) => Ok(()),
        Err(AppError::NotFound) | Err(AppError::Validation(_)) => Ok(()),
        Err(error) => Err(error),
    }
}

async fn referenced_records_exist(pool: &sqlx::PgPool, options: &Options) -> AppResult<bool> {
    for (table, id) in [
        ("oauth_applications", options.application_id),
        ("statuses", options.thread_id),
        ("statuses", options.quoted_status_id),
    ] {
        let Some(id) = id else { continue };
        let exists: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS(SELECT 1 FROM {table} WHERE id = $1)"
        )))
        .bind(id)
        .fetch_one(pool)
        .await?;
        if !exists {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn user_disabled(pool: &sqlx::PgPool, account_id: i64) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT COALESCE(bool_or(disabled), FALSE) FROM users WHERE account_id = $1",
    )
    .bind(account_id)
    .fetch_one(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_reply_target_is_read_out_of_in_reply_to_id() {
        let params = json!({ "text": "hi", "in_reply_to_id": "42", "sensitive": true });
        let options = options_from_params(Some(&params));
        assert_eq!(options.text.as_deref(), Some("hi"));
        assert_eq!(options.thread_id, Some(42));
        assert_eq!(options.sensitive, Some(true));
    }

    #[test]
    fn a_scheduled_status_never_reschedules_itself() {
        let params = json!({ "text": "hi", "scheduled_at": "2030-01-01T00:00:00Z" });
        assert!(options_from_params(Some(&params)).scheduled_at.is_none());
    }
}
