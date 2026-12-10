use crate::vendor::ruby_string::is_blank;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::Value;

use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::lib::activitypub::activity::MAX_JSON_SIZE;
use crate::error::{AppError, AppResult};
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/inbox", post(shared))
        .route("/actor/inbox", post(shared))
        .route("/users/{account_username}/inbox", post(by_username))
        .route("/ap/users/{account_id}/inbox", post(by_account_id))
}

async fn shared(State(state): State<AppState>, env: RequestEnv) -> AppResult<Response> {
    create(&state, None, &env).await
}

async fn by_username(
    State(state): State<AppState>,
    Path(username): Path<String>,
    env: RequestEnv,
) -> AppResult<Response> {
    create(&state, Some(Param::Username(&username)), &env).await
}

async fn by_account_id(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    env: RequestEnv,
) -> AppResult<Response> {
    create(&state, Some(Param::IdString(&account_id)), &env).await
}

async fn create(
    state: &AppState,
    param: Option<Param<'_>>,
    env: &RequestEnv,
) -> AppResult<Response> {
    let delivered_to = match param {
        Some(param) => {
            match crate::app::controllers::concerns::account_owned_concern::require_account_with_pending(
                state, param, true, true,
            )
            .await?
            {
                Ok(account) => Some(account),
                Err(response) => return Ok(response),
            }
        }
        None => None,
    };

    if env.content_length() > MAX_JSON_SIZE as i64 {
        return Ok(StatusCode::PAYLOAD_TOO_LARGE.into_response());
    }

    decorate_trace(&env.body);

    if unknown_affected_account(state, &env.body).await? {
        return Ok(StatusCode::ACCEPTED.into_response());
    }

    let verification =
        crate::app::controllers::concerns::signature_verification::verify(state, env).await?;
    let Some(actor) = verification.account() else {
        return Ok(verification.failure_response());
    };

    upgrade_account(state, actor).await?;
    process_collection_synchronization(state, env, actor).await?;

    let mut redis = state.redis.clone();
    let body = String::from_utf8_lossy(&env.body).into_owned();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::activitypub_processing(),
        vec![
            Value::from(actor.id),
            Value::String(body),
            delivered_to
                .as_ref()
                .map_or(Value::Null, |account| Value::from(account.id)),
            Value::String("Account".to_owned()),
        ],
    )
    .await?;

    Ok(StatusCode::ACCEPTED.into_response())
}

fn decorate_trace(body: &[u8]) {
    let Ok(payload) = serde_json::from_slice::<Value>(body) else {
        return;
    };
    crate::app::lib::activitypub::opentelemetry::decorate_current_span(&payload);
}

async fn unknown_affected_account(state: &AppState, body: &[u8]) -> AppResult<bool> {
    let Ok(json) = serde_json::from_slice::<Value>(body) else {
        return Ok(false);
    };
    let Some(object) = json.as_object() else {
        return Ok(false);
    };

    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(kind, "Delete" | "Update") {
        return Ok(false);
    }

    let actor = object
        .get("actor")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if is_blank(actor) {
        return Ok(false);
    }

    let target = crate::app::helpers::json_ld_helper::value_or_id(
        object.get("object").unwrap_or(&Value::Null),
    );
    if target.as_ref().and_then(Value::as_str) != Some(actor) {
        return Ok(false);
    }

    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE uri = $1)")
        .bind(actor)
        .fetch_one(state.reading())
        .await?;
    Ok(!exists)
}

async fn upgrade_account(
    state: &AppState,
    actor: &crate::models::account::AccountRow,
) -> AppResult<()> {
    let mut redis = state.redis.clone();

    if actor.is_ostatus() {
        sqlx::query(
            "UPDATE accounts SET last_webfingered_at = NULL, \
             updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 AND last_webfingered_at IS NOT NULL",
        )
        .bind(actor.id)
        .execute(state.writing())
        .await?;
        crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::resolve_account(),
            vec![Value::String(actor.acct())],
        )
        .await?;
    }

    if let Some(host) = crate::app::lib::delivery_failure_tracker::host_for(&actor.inbox_url) {
        crate::app::lib::delivery_failure_tracker::track_success(
            state.writing(),
            &mut redis,
            &host,
        )
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    }

    Ok(())
}

async fn process_collection_synchronization(
    state: &AppState,
    env: &RequestEnv,
    actor: &crate::models::account::AccountRow,
) -> AppResult<()> {
    let Some(raw) = env
        .header("collection-synchronization")
        .filter(|value| !is_blank(value))
    else {
        return Ok(());
    };

    if crate::config::env::is_true(&state.env, "DISABLE_FOLLOWERS_SYNCHRONIZATION") {
        return Ok(());
    }

    let Ok(params) = crate::app::lib::signature_parser::parse(raw) else {
        tracing::warn!("Error parsing Collection-Synchronization header");
        return Ok(());
    };

    let payload = Value::Object(
        params
            .into_iter()
            .map(|(key, value)| (key, Value::String(value)))
            .collect(),
    );

    let now = chrono::Utc::now();
    let date = crate::app::services::activitypub_context::http_date(now);
    let loader = state.runtime.loader(&date);
    let mut redis = state.redis.clone();
    let pool = state.writing().clone();
    let mut context = state
        .runtime
        .context(&pool, &mut redis, &loader, &date, now);

    crate::app::services::activitypub_prepare_followers_synchronization_service::call(
        &mut context,
        actor,
        &payload,
    )
    .await
}
