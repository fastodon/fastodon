use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/languages", get(show))
}

pub fn render_languages() -> Value {
    Value::Array(
        crate::app::presenters::language_presenter::Language::all()
            .iter()
            .map(|language| ap_serializer::render_rest(&rest_serializer::language(language)))
            .collect(),
    )
}

pub async fn show() -> AppResult<Response> {
    let mut response = Json(render_languages()).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
