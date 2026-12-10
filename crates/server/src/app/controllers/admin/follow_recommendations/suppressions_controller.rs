//! `Admin::FollowRecommendations::SuppressionsController`: a moderator keeps an account out of
//! follow recommendations from its admin page, or lets it back in.

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_redirect, finish_response,
};
use crate::error::AppError;
use crate::models::form::account_batch::{AccountBatch, Authorizer, Services};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/accounts/{account_id}/follow_recommendations/suppression",
        post(create).delete(destroy),
    )
}

pub async fn create(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    path: Path<String>,
) -> Response {
    change(state, peer, headers, path, true).await
}

pub async fn destroy(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    path: Path<String>,
) -> Response {
    change(state, peer, headers, path, false).await
}

async fn change(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    suppress: bool,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let current_account_id = authorize(&web, |actor| {
            if suppress {
                crate::policies::follow_recommendation::suppress(actor)
            } else {
                crate::policies::follow_recommendation::unsuppress(actor)
            }
        })?;

        // `account_ids: [params[:account_id]]`: an id that casts to nil matches no account.
        let batch = AccountBatch {
            action: Some(
                if suppress {
                    "suppress_follow_recommendation"
                } else {
                    "unsuppress_follow_recommendation"
                }
                .to_owned(),
            ),
            current_account_id: Some(current_account_id),
            account_ids: crate::vendor::active_model::id_lookup_value(&account_id)
                .into_iter()
                .collect(),
            select_all_matching: None,
            query_ids: Vec::new(),
        };
        let allowed = || Ok(());
        let deny_account = |_: &crate::models::account::AccountRow| Err(AppError::NotPermitted);
        let deny_report = |_: i64| Err(AppError::NotPermitted);
        let mut redis = state.redis.clone();
        let mut services = Services {
            pool: state.writing(),
            redis: &mut redis,
            config: &state.runtime.config,
            renderer: &state.runtime.renderer,
        };
        crate::models::form::account_batch::save(
            &mut services,
            &batch,
            &Authorizer {
                suppress_follow_recommendation: &allowed,
                unsuppress_follow_recommendation: &allowed,
                approve_user: &deny_account,
                reject_user: &deny_account,
                suspend_account: &deny_account,
                update_report: &deny_report,
            },
        )
        .await?;

        Ok(finish_redirect(
            &mut web,
            &format!(
                "/admin/accounts/{}",
                crate::config::routes::escape_segment(&account_id)
            ),
        ))
    }
    .await;
    finish_response(&mut web, result)
}
