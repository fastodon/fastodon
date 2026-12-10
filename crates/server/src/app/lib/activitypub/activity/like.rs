use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use super::Activity;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account;
use crate::models::favourite::Favourite;
use crate::models::status::StatusRow;
use crate::models::trends;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    MissingStatus,
    NonLocalStatus,
    DeletedFirst,
    AlreadyFavourited,
    Created(Favourite),
}

pub async fn perform(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_manager: &TagManager,
    ostatus: &OStatusTagManager,
    now: DateTime<Utc>,
) -> AppResult<Outcome> {
    let object_uri = activity.object_uri();
    let Some(status_id) = activity
        .status_from_uri(pool, object_uri.as_deref(), tag_manager, ostatus)
        .await?
    else {
        return Ok(Outcome::MissingStatus);
    };
    let status = StatusRow::find(pool, status_id).await?;
    let author = account::find(pool, status.account_id).await?;
    if !author.is_local() {
        return Ok(Outcome::NonLocalStatus);
    }
    let activity_uri = match crate::app::helpers::json_ld_helper::value_or_id(
        activity.json().get("id").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => uri,
        _ => String::new(),
    };
    if activity.delete_arrived_first(redis, &activity_uri).await? {
        return Ok(Outcome::DeletedFirst);
    }
    if Favourite::find_by_pair(pool, activity.account().id, status.id)
        .await?
        .is_some()
    {
        return Ok(Outcome::AlreadyFavourited);
    }

    let favourite = Favourite::create(pool, redis, activity.account().id, status.id).await?;
    workers::perform_async(
        redis,
        workers::local_notification(),
        vec![
            serde_json::json!(status.account_id),
            serde_json::json!(favourite.id),
            serde_json::json!("Favourite"),
            serde_json::json!("favourite"),
        ],
    )
    .await?;
    trends::statuses::register(pool, redis, &status, now).await?;
    Ok(Outcome::Created(favourite))
}
