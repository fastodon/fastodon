use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::notification_policy::{NotificationPolicy, Policy};
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/notifications/policy",
        get(show).patch(update).put(update),
    )
}

#[derive(Debug, Default, Deserialize)]
pub struct PolicyParams {
    pub filter_not_following: Option<Value>,
    pub filter_not_followers: Option<Value>,
    pub filter_new_accounts: Option<Value>,
    pub filter_private_mentions: Option<Value>,
    pub filter_bots: Option<Value>,
}

fn flag(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => crate::vendor::active_model::cast(Some(text.as_str())),
        Value::Number(number) => number.as_i64().map(|value| value != 0),
        _ => Some(false),
    }
}

pub async fn serialize(state: &AppState, record: &NotificationPolicy) -> AppResult<Value> {
    let counts = NotificationPolicy::summarize(state.reading(), record.account_id).await?;

    Ok(ap_serializer::render_rest(
        &rest_serializer::v1_notification_policy(&rest_serializer::V1NotificationPolicy {
            accept_not_following: record.for_not_following == Policy::Accept,
            accept_not_followers: record.for_not_followers == Policy::Accept,
            accept_new_accounts: record.for_new_accounts == Policy::Accept,
            accept_private_mentions: record.for_private_mentions == Policy::Accept,
            accept_bots: record.for_bots == Policy::Accept,
            pending_requests_count: counts.pending_requests_count,
            pending_notifications_count: counts.pending_notifications_count,
        }),
    ))
}

pub async fn show(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:notifications"])?;

    let record =
        NotificationPolicy::find_or_initialize_for_account(state.reading(), user.account_id)
            .await?;
    Ok(Json(serialize(&state, &record).await?))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:notifications"])?;

    let record =
        NotificationPolicy::find_or_initialize_for_account(state.reading(), user.account_id)
            .await?;
    let params: PolicyParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;

    let updated = record
        .update_v1_compat(
            state.writing(),
            flag(params.filter_not_following.as_ref()),
            flag(params.filter_not_followers.as_ref()),
            flag(params.filter_new_accounts.as_ref()),
            flag(params.filter_private_mentions.as_ref()),
            flag(params.filter_bots.as_ref()),
        )
        .await?;

    Ok(Json(serialize(&state, &updated).await?))
}
