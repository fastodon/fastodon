//! `Admin::Reports::ActionsController`: kept by upstream until after 5.0.0; both actions send the
//! moderator to the moderation action form of the reported account.

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_redirect, finish_response,
};
use crate::error::AppError;
use crate::models::report::Report;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/reports/{report_id}/actions", post(redirect))
        .route("/admin/reports/{report_id}/actions/preview", post(redirect))
}

/// `preview` and `create`: `authorize @target_account, :show?`, then
/// `redirect_to new_admin_account_moderation_action_path(account_id: @target_account.id)`.
pub async fn redirect(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(report_id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let report_id =
            crate::vendor::active_model::id_lookup_value(&report_id).ok_or(AppError::NotFound)?;
        let report = Report::find(state.reading(), report_id).await?;
        let account =
            crate::models::account::find(state.reading(), report.target_account_id).await?;
        authorize(&web, crate::policies::account::show)?;
        Ok(finish_redirect(
            &mut web,
            &format!("/admin/accounts/{}/moderation_action/new", account.id),
        ))
    }
    .await;
    finish_response(&mut web, result)
}
