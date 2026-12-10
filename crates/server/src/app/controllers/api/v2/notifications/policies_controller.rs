use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::notification_policy::{NotificationPolicy, Policy, PolicyChanges};
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v2/notifications/policy",
        get(show).patch(update).put(update),
    )
}

#[derive(Debug, Default, Deserialize)]
pub struct PolicyParams {
    pub for_not_following: Option<String>,
    pub for_not_followers: Option<String>,
    pub for_new_accounts: Option<String>,
    pub for_private_mentions: Option<String>,
    pub for_limited_accounts: Option<String>,
    pub for_bots: Option<String>,
}

fn policy(value: Option<&String>) -> AppResult<Option<Policy>> {
    match value {
        None => Ok(None),
        Some(name) => Policy::from_name(name).map(Some).ok_or_else(|| {
            AppError::Validation(format!("'{name}' is not a valid notification policy"))
        }),
    }
}

pub async fn serialize(state: &AppState, record: &NotificationPolicy) -> AppResult<Value> {
    let counts = NotificationPolicy::summarize(state.reading(), record.account_id).await?;

    Ok(ap_serializer::render_rest(
        &rest_serializer::notification_policy(&rest_serializer::NotificationPolicy {
            for_not_following: Some(record.for_not_following.name().to_owned()),
            for_not_followers: Some(record.for_not_followers.name().to_owned()),
            for_new_accounts: Some(record.for_new_accounts.name().to_owned()),
            for_private_mentions: Some(record.for_private_mentions.name().to_owned()),
            for_limited_accounts: Some(record.for_limited_accounts.name().to_owned()),
            for_bots: Some(record.for_bots.name().to_owned()),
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
        .update(
            state.writing(),
            PolicyChanges {
                for_not_following: policy(params.for_not_following.as_ref())?,
                for_not_followers: policy(params.for_not_followers.as_ref())?,
                for_new_accounts: policy(params.for_new_accounts.as_ref())?,
                for_private_mentions: policy(params.for_private_mentions.as_ref())?,
                for_limited_accounts: policy(params.for_limited_accounts.as_ref())?,
                for_bots: policy(params.for_bots.as_ref())?,
            },
        )
        .await?;

    Ok(Json(serialize(&state, &updated).await?))
}
