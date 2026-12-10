//! `Api::V2::Admin::ServerChecksController`.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::serializers::{ap_serializer, rest_serializer};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v2/admin/server_checks", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
) -> AppResult<Response> {
    // `authorize_if_got_token! :'admin:read'`
    admin_base::authorize_read(&user)?;
    let pundit = admin_base::pundit(&state, &user).await?;
    pundit.authorize(crate::policies::server_check::index)?;

    let checks = crate::app::controllers::admin::server_checks_controller::checks_for(
        &state,
        &pundit.actor(),
    )
    .await?;
    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let routes = &state.runtime.renderer.ctx.routes;
    let docs: Vec<_> = checks
        .iter()
        .map(|check| rest_serializer::admin_server_check(check, &locale, routes))
        .collect();
    Ok(Json(ap_serializer::render_rest_collection(&docs)).into_response())
}
