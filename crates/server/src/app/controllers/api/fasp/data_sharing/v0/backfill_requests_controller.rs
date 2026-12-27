use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::json;

use crate::app::controllers::api::fasp::base_controller::{self, Rendered};
use crate::error::AppResult;
use crate::models::fasp::backfill_request::{self, BackfillRequest};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const DEFAULT_MAX_COUNT: i32 = 100;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/fasp/data_sharing/v0/backfill_requests", post(create))
}

pub fn integer_cast(raw: &str) -> Option<i32> {
    match crate::vendor::active_model::cast_integer(raw) {
        Some(crate::vendor::active_model::CastInteger::In(value)) => Some(value as i32),
        Some(crate::vendor::active_model::CastInteger::OutOfRange) | None => None,
    }
}

pub fn is_integer(raw: &str) -> bool {
    let mut characters = raw.chars().peekable();
    if characters.peek().is_some_and(|c| matches!(c, '+' | '-')) {
        characters.next();
    }
    let digits: Vec<char> = characters.collect();
    !digits.is_empty() && digits.iter().all(char::is_ascii_digit)
}

pub fn integer_param(raw: Option<&str>) -> (Option<i32>, bool) {
    match raw {
        None => (Some(DEFAULT_MAX_COUNT), true),
        Some(raw) => (integer_cast(raw), is_integer(raw)),
    }
}

pub async fn create(State(state): State<AppState>, env: RequestEnv) -> AppResult<Response> {
    let provider = match base_controller::authenticate(&state, &env).await {
        Ok(provider) => provider,
        Err(response) => return Ok(response.into_response()),
    };

    let Some(format) = base_controller::respond_to_json(&env) else {
        return Ok(base_controller::respond_with_error(&state, &env, 406));
    };

    let params = Parameters::from_body(
        env.header("content-type").unwrap_or_default(),
        &env.body,
        &env.query_string,
    )?;

    let category = params.string("category");
    let (max_count, max_count_is_number) = integer_param(params.string("maxCount").as_deref());

    let mut invalid = !backfill_request::validate(category.as_deref(), max_count).is_empty();
    invalid |= !max_count_is_number;

    if invalid {
        return base_controller::sign_response(&provider, Rendered::head(422, Some(&format)));
    }

    let mut redis = state.redis.clone();
    let request = BackfillRequest::create(
        state.writing(),
        &mut redis,
        provider.id,
        category.as_deref().unwrap_or_default(),
        max_count.unwrap_or(DEFAULT_MAX_COUNT),
    )
    .await?;

    base_controller::sign_response(
        &provider,
        Rendered::json(201, &json!({ "backfillRequest": { "id": request.id } })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_count_follows_the_rails_cast_and_numericality_rules() {
        assert_eq!(integer_param(None), (Some(100), true));
        assert_eq!(integer_param(Some("50")), (Some(50), true));
        assert_eq!(integer_param(Some("+50")), (Some(50), true));
        assert_eq!(integer_param(Some("abc")), (Some(0), false));
        assert_eq!(integer_param(Some("")), (None, false));
        assert_eq!(integer_param(Some("12abc")), (Some(12), false));
    }
}
