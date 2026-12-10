use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Map, Value};

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::config::cache;
use crate::error::AppResult;
use crate::AppState;

pub const CACHE_KEY: &str = "translation_service/languages";
pub const EXPIRES_IN: i64 = 7 * 24 * 60 * 60;
pub const UNDETERMINED: &str = "und";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/translation_languages", get(show))
}

pub fn languages(
    service: &crate::app::lib::translation_service::Service,
    environment: &crate::app::lib::request::Environment,
) -> AppResult<Value> {
    let pairs = service
        .languages(environment)
        .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?;

    let mut map = Map::new();
    let mut undetermined = None;
    for (source, targets) in pairs {
        match source {
            Some(source) => {
                map.insert(source, Value::from(targets));
            }
            None => undetermined = Some(Value::from(targets)),
        }
    }
    if let Some(targets) = undetermined {
        map.insert(UNDETERMINED.to_owned(), targets);
    }
    Ok(Value::Object(map))
}

pub async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let document = if crate::app::lib::translation_service::configured_p() {
        match cache::read(&mut redis, CACHE_KEY).await? {
            Some(cached) => cached,
            None => {
                let service = crate::app::lib::translation_service::configured()
                    .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?;
                let environment = state.request.clone();
                let computed =
                    crate::app::lib::request::detached(move || languages(&service, &environment))
                        .await?;
                cache::write_with_expiry(&mut redis, CACHE_KEY, &computed, Some(EXPIRES_IN))
                    .await?;
                computed
            }
        }
    } else {
        Value::Object(Map::new())
    };

    let mut response = Json(document).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
