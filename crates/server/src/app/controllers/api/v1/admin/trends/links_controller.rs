use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::api::v1::trends::{base_controller, links_controller};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::preview_card::PreviewCard;
use crate::policies;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/trends/links", get(index))
        .route("/api/v1/admin/trends/links/{id}/approve", post(approve))
        .route("/api/v1/admin/trends/links/{id}/reject", post(reject))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    admin_base::authorize_read(&user)?;
    let admin = base_controller::manage_taxonomies(&state, &user).await?;
    links_controller::show(state, user, raw, admin).await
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
        .authorize(policies::preview_card::review)?;
    let id = crate::auth::parse_id(&id)?;

    let card = PreviewCard::find(state.reading(), id).await?;
    let card = card.set_trendable(state.writing(), trendable).await?;

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    let history = crate::models::trends_history::History::new("links", card.id)
        .as_json(&mut redis, chrono::Utc::now())
        .await?;
    let facts = crate::app::lib::inline_renderer::preview_card_facts(
        state.reading(),
        &mut redis,
        renderer,
        &card,
        card.url.clone(),
        None,
    )
    .await?;

    Ok(Json(ap_serializer::render_rest(
        &rest_serializer::admin_trends_link(
            &renderer.ctx,
            &facts,
            history,
            card.id,
            card.requires_review(state.reading()).await?,
        ),
    ))
    .into_response())
}
