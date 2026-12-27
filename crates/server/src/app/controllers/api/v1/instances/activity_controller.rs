use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::cache_concern;
use crate::app::lib::activity_tracker::{ActivityTracker, Kind};
use crate::error::AppResult;
use crate::AppState;

pub const WEEKS_OF_ACTIVITY: i64 = 12;
pub const CACHE_KEY: &str = "api/v1/instances/activity/show";
pub const EXPIRES_IN: i64 = 24 * 60 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/activity", get(show))
}

pub fn week_edge_days(weeks_ago: i64, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let start = now - Duration::weeks(weeks_ago);
    (start, start + Duration::days(6))
}

pub async fn activity(
    redis: &mut redis::aio::ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let statuses = ActivityTracker::new("activity:statuses:local", Kind::Basic);
    let logins = ActivityTracker::new("activity:logins", Kind::Unique);
    let registrations = ActivityTracker::new("activity:accounts:local", Kind::Basic);

    let mut weeks = Vec::with_capacity(WEEKS_OF_ACTIVITY as usize);
    for weeks_ago in 0..WEEKS_OF_ACTIVITY {
        let (start, end) = week_edge_days(weeks_ago, now);
        weeks.push(json!({
            "week": start.timestamp().to_string(),
            "statuses": statuses.sum(redis, start, end).await?.to_string(),
            "logins": logins.sum(redis, start, end).await?.to_string(),
            "registrations": registrations.sum(redis, start, end).await?.to_string(),
        }));
    }
    Ok(Value::Array(weeks))
}

pub async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let enabled = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "activity_api_enabled")
        .await?;
    if !enabled || state.runtime.config.limited_federation_mode {
        // `head 404`: no body.
        return Ok(axum::http::StatusCode::NOT_FOUND.into_response());
    }

    let mut cache_redis = state.redis.clone();
    let body =
        cache_concern::render_with_cache(&mut cache_redis, CACHE_KEY, EXPIRES_IN, || async move {
            Ok(activity(&mut redis, Utc::now()).await?.to_string())
        })
        .await?;

    let mut response = (
        [(
            CONTENT_TYPE,
            crate::support::action_dispatch::mime::JSON_UTF8,
        )],
        body,
    )
        .into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
