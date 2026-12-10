use axum::extract::{Path, State};
use axum::http::HeaderValue;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller::{self, Overrides};
use crate::app::lib::rate_limiter::{Family, RateLimiter};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::status::StatusRow;
use crate::AppState;

pub const LOCK_AUTORELEASE: std::time::Duration = std::time::Duration::from_secs(15 * 60);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/statuses/{status_id}/reblog", post(create))
        .route("/api/v1/statuses/{status_id}/unreblog", post(destroy))
}

#[derive(Debug, Default, Deserialize)]
pub struct ReblogParams {
    pub visibility: Option<String>,
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:statuses"])?;
    let status_id = crate::auth::parse_id(&status_id)?;
    let reblogged = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    let account = crate::models::account::find(state.reading(), user.account_id).await?;
    let params: ReblogParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;

    let mut redis = state.redis.clone();
    let mut lock_redis = state.redis.clone();
    let name = format!("reblog:{}:{}", user.account_id, reblogged.id);
    let options = crate::app::services::reblog_service::Options {
        visibility: params.visibility.clone(),
        with_rate_limit: true,
    };

    let locked = crate::models::concerns::lockable::with_redis_lock(
        &mut lock_redis,
        &name,
        LOCK_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || async {
            crate::app::services::reblog_service::call(
                state.writing(),
                &mut redis,
                &account,
                &reblogged,
                &options,
            )
            .await
        },
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    let status = locked.transpose()?.ok_or(AppError::TemporaryProblem)?;

    let document =
        base_controller::render_status(&state, status.id, user.account_id, &Overrides::default())
            .await?;
    let mut response = Json(document).into_response();
    apply_rate_limit_headers(&mut response, &state, user.account_id).await?;
    Ok(response)
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:statuses"])?;
    let status_id = crate::auth::parse_id(&status_id)?;

    let mut redis = state.redis.clone();
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM statuses WHERE deleted_at IS NULL AND account_id = $1 \
         AND reblog_of_id = $2 ORDER BY id DESC LIMIT 1",
    )
    .bind(user.account_id)
    .bind(status_id)
    .fetch_optional(state.reading())
    .await?;

    let (reblog, count) = match existing {
        Some(id) => {
            let mut status = StatusRow::find(state.reading(), id).await?;
            let reblog = StatusRow::find(state.reading(), status_id).await?;
            let count = (reblogs_count(&state, reblog.id).await? - 1).max(0);
            status.discard_with_reblogs(state.writing()).await?;
            crate::app::workers::perform_async(
                &mut redis,
                crate::app::workers::removal(),
                vec![Value::from(status.id)],
            )
            .await?;
            (reblog, count)
        }
        None => {
            let reblog =
                base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
            let count = reblogs_count(&state, reblog.id).await?;
            (reblog, count)
        }
    };

    Ok(Json(
        base_controller::render_status(
            &state,
            reblog.id,
            user.account_id,
            &Overrides {
                reblogged: Some(false),
                reblogs_count: Some(count),
                ..Overrides::default()
            },
        )
        .await?,
    ))
}

async fn reblogs_count(state: &AppState, status_id: i64) -> AppResult<i64> {
    Ok(
        crate::models::status_stat::StatusStat::find_by_status(state.reading(), status_id)
            .await?
            .map(|stat| stat.counters().reblogs_count)
            .unwrap_or(0),
    )
}

async fn apply_rate_limit_headers(
    response: &mut Response,
    state: &AppState,
    account_id: i64,
) -> AppResult<()> {
    let now = chrono::Utc::now();
    let mut redis = state.redis.clone();
    let limiter = RateLimiter::new(account_id, Family::Statuses, now.timestamp());
    let headers = limiter
        .to_headers(&mut redis, now)
        .await
        .map_err(|error| match error {
            crate::app::lib::rate_limiter::Error::RateLimitExceeded => AppError::RateLimitExceeded,
            crate::app::lib::rate_limiter::Error::Redis(error) => AppError::Redis(error),
        })?;

    for (name, value) in [
        ("x-ratelimit-limit", headers.limit),
        ("x-ratelimit-remaining", headers.remaining),
        ("x-ratelimit-reset", headers.reset),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
    Ok(())
}
