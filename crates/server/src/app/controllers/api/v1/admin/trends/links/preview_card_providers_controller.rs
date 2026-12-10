use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::concerns::api::pagination::{self, query_pairs, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::preview_card_provider::{self, PreviewCardProvider};
use crate::policies;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const LIMIT: i64 = 100;

pub const PAGINATION_PARAMS: [&str; 1] = ["limit"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/trends/links/publishers", get(index))
        .route(
            "/api/v1/admin/trends/links/publishers/{id}/approve",
            post(approve),
        )
        .route(
            "/api/v1/admin/trends/links/publishers/{id}/reject",
            post(reject),
        )
}

fn rendered(record: &PreviewCardProvider) -> Value {
    ap_serializer::render_rest(&rest_serializer::admin_preview_card_provider(
        &rest_serializer::AdminPreviewCardProvider {
            id: record.id,
            domain: record.domain.clone(),
            trendable: record.trendable,
            reviewed_at: record.reviewed_at.map(|at| at.and_utc()),
            requested_review_at: record.requested_review_at.map(|at| at.and_utc()),
            requires_review: record.requires_review(),
        },
    ))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    admin_base::authorize_read(&user)?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(LIMIT, None);

    let records =
        preview_card_provider::paginated_by_id(state.reading(), limit, params.cursor()).await?;

    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::preview_card_provider::index)?;

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_admin_trends_links_preview_card_providers_url();
    let carried: Vec<(String, String)> = query_pairs(raw.as_deref())
        .into_iter()
        .filter(|(key, _)| PAGINATION_PARAMS.contains(&key.as_str()))
        .collect();
    let window = pagination::window_with(&base, &carried, &ids, limit, true);

    let body: Vec<Value> = records.iter().map(rendered).collect();
    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(body)),
    )
        .into_response())
}

pub async fn approve(
    state: State<AppState>,
    user: OptionalCurrentUser,
    id: Path<String>,
) -> AppResult<Response> {
    review(state, user, id, true).await
}

pub async fn reject(
    state: State<AppState>,
    user: OptionalCurrentUser,
    id: Path<String>,
) -> AppResult<Response> {
    review(state, user, id, false).await
}

async fn review(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    trendable: bool,
) -> AppResult<Response> {
    admin_base::authorize_write(&user)?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::preview_card_provider::review)?;
    let id = crate::auth::parse_id(&id)?;

    let record = PreviewCardProvider::find(state.reading(), id).await?;
    let record = record
        .update_review(state.writing(), trendable, chrono::Utc::now().naive_utc())
        .await?;

    Ok(Json(rendered(&record)).into_response())
}
