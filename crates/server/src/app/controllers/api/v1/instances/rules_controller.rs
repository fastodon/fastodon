use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::AppResult;
use crate::models::rule::Rule;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/rules", get(index))
}

pub async fn index(State(state): State<AppState>) -> AppResult<Response> {
    let mut documents = Vec::new();
    for rule in Rule::ordered(state.reading()).await? {
        let translations = rule.translations(state.reading()).await?;
        documents.push(ap_serializer::render_rest(&rest_serializer::rule(
            &rule.facts(&translations),
        )));
    }

    let mut response = Json(Value::Array(documents)).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
