use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Map, Value};

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::AppResult;
use crate::AppState;

pub const UNDETERMINED: &str = "und";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/translation_languages", get(show))
}

pub async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let document = if crate::app::lib::translation_service::configured_p() {
        let service = crate::app::lib::translation_service::configured()
            .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?;
        // No `rescue_from` for the service's errors here, unlike `TranslationsController`.
        let languages = crate::app::services::translate_status_service::languages(
            &mut state.redis.clone(),
            &service,
            &state.request,
            |error| crate::error::AppError::Internal(format!("{error:?}")),
        )
        .await?;
        // `@languages['und'] = @languages.delete(nil)`
        let mut map = Map::new();
        let mut undetermined = None;
        for (source, targets) in languages {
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
        Value::Object(map)
    } else {
        Value::Object(Map::new())
    };

    let mut response = Json(document).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
