//! `Admin::Trends::ApprovalsController`: a moderator allows or disallows an account's posts in
//! trends from its admin page.

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_redirect, finish_response,
};
use crate::error::AppError;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/accounts/{account_id}/trends/approval",
        post(create).delete(destroy),
    )
}

pub async fn create(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    path: Path<String>,
) -> Response {
    review(state, peer, headers, path, true).await
}

pub async fn destroy(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    path: Path<String>,
) -> Response {
    review(state, peer, headers, path, false).await
}

async fn review(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    trendable: bool,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id =
            crate::vendor::active_model::id_lookup_value(&account_id).ok_or(AppError::NotFound)?;
        let account = crate::models::account::find(state.reading(), account_id).await?;
        authorize(&web, crate::policies::account::review)?;

        // `account.update(trendable:, reviewed_at: Time.now.utc)`.
        sqlx::query(
            "UPDATE accounts SET trendable = $2, reviewed_at = $3, updated_at = $3 WHERE id = $1",
        )
        .bind(account.id)
        .bind(trendable)
        .bind(chrono::Utc::now().naive_utc())
        .execute(state.writing())
        .await?;
        let mut redis = state.redis.clone();
        account.enqueue_accounts_index(&mut redis).await?;

        Ok(finish_redirect(
            &mut web,
            &crate::config::Routes::admin_account_path(account.id),
        ))
    }
    .await;
    finish_response(&mut web, result)
}
