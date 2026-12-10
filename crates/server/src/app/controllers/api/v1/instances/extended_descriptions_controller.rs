use crate::vendor::ruby_string::is_blank;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/extended_description", get(show))
}

pub async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let record = crate::models::extended_description::current(state.reading()).await?;
    let content = match record.text.as_deref() {
        Some(text) if !is_blank(text) => crate::app::lib::markdown::render(text),
        _ => String::new(),
    };

    let document = ap_serializer::render_rest(&rest_serializer::extended_description(
        &rest_serializer::ExtendedDescription {
            updated_at: record.updated_at.map(|at| at.and_utc()),
            text: record.text.clone(),
            content,
        },
    ));

    let mut response = Json(document).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
