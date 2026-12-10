use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/privacy_policy", get(show))
}

pub async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let record =
        crate::models::privacy_policy::current(state.reading(), &state.web.privacy_policy).await?;
    let domain = state.runtime.renderer.tag_manager.local_domain.clone();
    let content = crate::app::lib::markdown::render_strict_with_domain(
        record.text.as_deref().unwrap_or_default(),
        &domain,
    );

    let document = ap_serializer::render_rest(&rest_serializer::privacy_policy(
        &rest_serializer::PrivacyPolicy {
            updated_at: record
                .updated_at
                .unwrap_or_else(crate::models::privacy_policy::default_updated_at)
                .and_utc(),
            content,
        },
    ));

    let mut response = Json(document).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
