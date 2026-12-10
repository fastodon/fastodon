use redis::AsyncCommands;
use serde_json::Value;

use super::Activity;
use crate::app::services::activitypub_context::Context;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;

pub const PROCESSING_COOLDOWN: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    NotOrigin,
    AlreadyProcessing,
    UnusableTarget,
    Moved(i64),
}

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
) -> AppResult<Outcome> {
    let origin = crate::models::account::find(context.pool, activity.account().id).await?;
    let object_uri = activity.object_uri();

    if Some(origin.uri.as_str()) != object_uri.as_deref() {
        return Ok(Outcome::NotOrigin);
    }

    let key = format!("move_in_progress:{}", origin.id);
    let claimed: bool = redis::cmd("SET")
        .arg(&key)
        .arg("true")
        .arg("NX")
        .arg("EX")
        .arg(PROCESSING_COOLDOWN)
        .query_async::<Option<String>>(context.redis)
        .await?
        .is_some();
    if !claimed {
        return Ok(Outcome::AlreadyProcessing);
    }

    let outcome = process(context, storage, activity, &origin).await;
    match outcome {
        Ok(Outcome::UnusableTarget) | Err(_) => {
            let _: i64 = context.redis.del(&key).await?;
        }
        _ => {}
    }
    outcome
}

async fn process(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    origin: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let target_uri = match crate::app::helpers::json_ld_helper::value_or_id(
        activity.json().get("target").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => uri,
        _ => return Ok(Outcome::UnusableTarget),
    };

    let fetched = crate::app::services::activitypub_fetch_remote_account_service::call(
        context,
        storage,
        &target_uri,
        &crate::app::services::activitypub_fetch_remote_account_service::Options {
            suppress_errors: true,
            ..Default::default()
        },
    )
    .await?;

    let Some(target) = fetched.ok().flatten() else {
        return Ok(Outcome::UnusableTarget);
    };

    if target.decision(false).is_unavailable()
        || !target
            .also_known_as
            .as_deref()
            .unwrap_or_default()
            .contains(&origin.uri)
    {
        return Ok(Outcome::UnusableTarget);
    }

    sqlx::query(
        "UPDATE accounts SET moved_to_account_id = $2, updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(origin.id)
    .bind(target.id)
    .execute(context.pool)
    .await?;

    crate::support::chewy::strategy::mastodon::update(
        context.redis,
        crate::config::chewy::enabled_from_process(),
        crate::app::chewy::Index::Accounts,
        &[origin.id],
    )
    .await?;

    workers::perform_async(
        context.redis,
        workers::move_worker(),
        vec![serde_json::json!(origin.id), serde_json::json!(target.id)],
    )
    .await?;

    Ok(Outcome::Moved(target.id))
}
