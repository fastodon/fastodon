use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::app::controllers::api::v1::polls_controller;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/polls/{poll_id}/votes", post(create))
}

#[derive(Debug, Default, Deserialize)]
pub struct VoteParams {
    pub choices: Option<Value>,
}

pub fn parameter_missing(name: &str) -> AppError {
    AppError::InvalidParameter(format!(
        "param is missing or the value is empty or invalid: {name}"
    ))
}

pub fn choices(params: &VoteParams) -> AppResult<Vec<String>> {
    match params.choices.as_ref() {
        Some(Value::Array(values)) if !values.is_empty() => Ok(values.iter().map(choice).collect()),
        _ => Err(parameter_missing("choices")),
    }
}

fn choice(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.as_i64().is_none() && number.as_u64().is_none() => {
                float.trunc().to_string()
            }
            _ => number.to_string(),
        },
        other => other.to_string(),
    }
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(poll_id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:statuses"])?;
    let poll_id = crate::app::controllers::api::base_controller::parse_id(&poll_id)?;
    let poll = polls_controller::set_poll(&state, poll_id, Some(user.account_id)).await?;
    let account = crate::models::account::find(state.reading(), user.account_id).await?;

    let params: VoteParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;
    let choices = choices(&params)?;

    let author = crate::models::account::find(state.reading(), poll.account_id).await?;
    let status = crate::models::status::StatusRow::find(state.reading(), poll.status_id).await?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();

    let payload = |vote: &crate::models::poll_vote::PollVote| {
        crate::app::serializers::ap_serializer::render(
            &crate::app::serializers::ap_serializer::vote(
                &renderer.ctx,
                &crate::app::serializers::ap_serializer::Vote {
                    uri: vote.uri.clone(),
                    id: vote.id,
                    account: crate::app::lib::inline_renderer::account_ref(&account),
                    choice: vote.choice.to_string(),
                    poll_options: poll.options.clone(),
                    poll_status: crate::app::lib::inline_renderer::status_ref(
                        &status, &author, None,
                    ),
                    poll_account: crate::app::lib::inline_renderer::account_ref(&author),
                },
            ),
        )
        .to_string()
    };

    crate::app::services::vote_service::call(
        state.writing(),
        &mut redis,
        &account,
        &poll,
        &choices,
        &payload,
    )
    .await?;

    Ok(Json(
        polls_controller::render(&state, poll.id, Some(user.account_id)).await?,
    ))
}
