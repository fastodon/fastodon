use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::put;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller::{self, Overrides};
use crate::app::controllers::concerns::api::interaction_policies_concern::quote_approval_policy_or_default;
use crate::auth::AccessToken;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/statuses/{status_id}/interaction_policy",
        put(update).patch(update),
    )
}

pub async fn update(
    State(state): State<AppState>,
    user: AccessToken,
    Path(status_id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["write", "write:statuses"])?;
    user.require_user()?;

    if status.account_id != user.account_id {
        return Err(AppError::NotPermitted);
    }

    let params = crate::vendor::action_controller::Parameters::from_request(request).await?;
    let requested = params
        .get("quote_approval_policy")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let settings = crate::models::concerns::user::has_settings::HasSettings::load(
        state.writing(),
        user.user_id,
        &crate::models::user::mailer_locale(),
    )
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    let policy = quote_approval_policy_or_default(
        requested.as_deref(),
        &settings.setting_default_quote_policy(),
    )?;
    let policy =
        crate::models::status::saved_quote_policy(status.is_local(), status.visibility, policy);

    if status.quote_approval_policy != policy {
        sqlx::query(
            "UPDATE statuses SET quote_approval_policy = $2, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(status.id)
        .bind(policy)
        .execute(state.writing())
        .await?;
        status
            .trigger_update_webhooks(&mut state.redis.clone())
            .await?;

        broadcast_updates(&state, status.id).await?;
    }

    Ok(Json(
        base_controller::render_status(&state, status.id, user.account_id, &Overrides::default())
            .await?,
    )
    .into_response())
}

async fn broadcast_updates(state: &AppState, status_id: i64) -> AppResult<()> {
    let mut redis = state.redis.clone();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::distribution(),
        vec![
            Value::from(status_id),
            serde_json::json!({ "update": true, "skip_notifications": true }),
        ],
    )
    .await?;

    let updated_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::activitypub_status_update_distribution(),
        vec![
            Value::from(status_id),
            serde_json::json!({ "updated_at": updated_at }),
        ],
    )
    .await?;

    Ok(())
}
