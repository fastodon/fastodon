use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::serializers::oembed_serializer::{self, OEmbed};
use crate::error::{AppError, AppResult};
use crate::models::status::StatusRow;
use crate::policies::status_policy::StatusPolicyFacts;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/web/embeds/{id}", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    Path(id): Path<String>,
    env: RequestEnv,
) -> AppResult<Json<Value>> {
    let session =
        crate::app::controllers::api::web::base_controller::current_session(&state, &env).await?;
    let viewer_account_id = session.as_ref().map(|current| current.user.account_id);
    let id = id.parse::<i64>().map_err(|_| AppError::Status(404))?;

    let status = set_status(&state, id, viewer_account_id).await?;

    if status.is_hidden() {
        return Err(AppError::Status(404));
    }

    let renderer = &state.runtime.renderer;

    if status.is_local() {
        let account = crate::models::account::find(state.reading(), status.account_id).await?;
        return Ok(Json(oembed_serializer::serialize(
            renderer,
            &OEmbed {
                status_id: status.id,
                username: &account.username,
                display_name: &account.display_name,
                pretty_acct: &account.pretty_acct(),
                width: None,
                height: None,
            },
        )?));
    }

    if session.is_none() {
        return Err(AppError::Status(404));
    }

    let account = crate::models::account::find(state.reading(), status.account_id).await?;
    let conversation = crate::app::lib::inline_renderer::load_conversation(
        state.reading(),
        status.conversation_id,
    )
    .await?;
    let target = crate::app::lib::activitypub::tag_manager::Target::Status(
        crate::app::lib::inline_renderer::status_ref(&status, &account, conversation),
    );
    let url = renderer
        .ctx
        .uris
        .url_for(&target)
        .ok_or(AppError::Status(404))?;

    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let date = crate::app::services::activitypub_context::http_date(now);
    let fetched = crate::app::services::fetch_oembed_service::call(
        &mut redis,
        &url,
        &crate::app::services::fetch_oembed_service::CallOptions {
            html: None,
            cached_endpoint: None,
            cached_format: None,
            format: None,
        },
        &date,
        &state.runtime.environment,
    )
    .await?
    .ok_or(AppError::Status(404))?;

    let mut oembed = fetched.oembed;
    if let Some(html) = oembed.get("html").and_then(Value::as_str) {
        let sanitized = crate::vendor::sanitize::sanitize_oembed_fragment(html);
        oembed["html"] = Value::String(sanitized);
    }

    Ok(Json(oembed))
}

async fn set_status(
    state: &AppState,
    id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<StatusRow> {
    let status = StatusRow::find_by_id(state.reading(), id)
        .await?
        .ok_or(AppError::Status(404))?;
    let policy = StatusPolicyFacts::load(state.reading(), status.id, viewer_account_id).await?;
    if policy.show() {
        Ok(status)
    } else {
        Err(AppError::Status(404))
    }
}
