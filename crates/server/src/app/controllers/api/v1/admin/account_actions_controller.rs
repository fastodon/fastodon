use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::admin_account_action::{self, Attributes, Context};
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/admin/accounts/{account_id}/action", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(account_id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    user.require_scope(&["admin:write", "admin:write:accounts"])?;
    let account_id = crate::auth::parse_id(&account_id)?;

    let mut target = crate::models::account::find(state.reading(), account_id).await?;
    let pundit = admin_base::pundit(&state, &user).await?;
    pundit.authorize(policies::account::show)?;

    let params = Parameters::from_request(request).await?;
    let attributes = Attributes {
        action_type: params.string("type").unwrap_or_default(),
        text: params.string("text"),
        report_id: params
            .string("report_id")
            .as_deref()
            .map(crate::vendor::ruby_coerce::to_i),
        warning_preset_id: params
            .string("warning_preset_id")
            .as_deref()
            .map(crate::vendor::ruby_coerce::to_i),
        send_email_notification: params
            .bool("send_email_notification")
            .unwrap_or_else(crate::models::admin_base_action::is_send_email_notification_default),
        // Neither is permitted by `resource_params`, so both keep their attribute defaults.
        include_statuses: true,
        include_rule_violations: true,
    };

    let current_account_id = user
        .resource_owner()
        .map(|current| current.account_id)
        .ok_or(AppError::NotPermitted)?;

    let mut redis = state.redis.clone();
    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let actor = pundit.actor();
    let mut context = Context {
        pool: state.writing(),
        redis: &mut redis,
        actor: &actor,
        current_account_id,
        locale: &locale,
        now: chrono::Utc::now().naive_utc(),
    };
    admin_account_action::save(&mut context, &attributes, &mut target).await?;

    Ok(Json(json!({})).into_response())
}
