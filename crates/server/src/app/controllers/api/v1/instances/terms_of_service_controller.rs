use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::{AppError, AppResult};
use crate::models::terms_of_service::TermsOfService;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/instance/terms_of_service", get(index))
        .route("/api/v1/instance/terms_of_service/{date}", get(show))
}

pub async fn index(State(state): State<AppState>) -> AppResult<Response> {
    let record = TermsOfService::current(state.reading())
        .await?
        .ok_or(AppError::NotFound)?;
    respond(&state, record).await
}

pub async fn show(State(state): State<AppState>, Path(date): Path<String>) -> AppResult<Response> {
    let effective_date = date.parse::<chrono::NaiveDate>().ok();
    let record = TermsOfService::published(state.reading())
        .await?
        .into_iter()
        .find(|terms| terms.effective_date == effective_date && effective_date.is_some())
        .ok_or(AppError::NotFound)?;
    respond(&state, record).await
}

async fn respond(state: &AppState, record: TermsOfService) -> AppResult<Response> {
    let mut response = Json(serialize(state, &record).await?).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}

pub async fn serialize(state: &AppState, record: &TermsOfService) -> AppResult<Value> {
    let domain = state.runtime.renderer.tag_manager.local_domain.clone();
    let content = crate::app::lib::markdown::render_strict_with_domain(&record.text, &domain);
    let succeeded_by = record
        .succeeded_by(state.reading())
        .await?
        .and_then(|terms| terms.effective_date);

    Ok(ap_serializer::render_rest(
        &rest_serializer::terms_of_service(&rest_serializer::TermsOfService {
            effective_date: match record.effective_date {
                Some(date) => rest_serializer::TermsEffectiveDate::EffectiveDate(date),
                None => rest_serializer::TermsEffectiveDate::PublishedAt(
                    record.published_at.unwrap_or(record.created_at).and_utc(),
                ),
            },
            effective: record.is_effective(crate::models::terms_of_service::today_utc()),
            content,
            succeeded_by,
        }),
    ))
}
