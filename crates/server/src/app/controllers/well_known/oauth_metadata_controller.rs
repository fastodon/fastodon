use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::error::AppResult;
use crate::AppState;

pub const CACHE_KEY: &str = "well_known/oauth_metadata/show";
pub const CACHE_SECONDS: i64 = 15 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/.well-known/oauth-authorization-server", get(show))
}

pub async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let body = match crate::config::cache::read_raw(&mut redis, CACHE_KEY).await? {
        Some(body) => body,
        None => {
            let renderer = crate::app::lib::inline_renderer::Renderer::shared();
            let body =
                crate::app::presenters::oauth_metadata_presenter::OAuthMetadata::from_routes(
                    &renderer.ctx.routes,
                )
                .as_json()
                .to_string();
            crate::config::cache::write_raw_with_expiry(
                &mut redis,
                CACHE_KEY,
                &body,
                CACHE_SECONDS,
            )
            .await?;
            body
        }
    };
    Ok((
        [(
            CONTENT_TYPE,
            crate::support::action_dispatch::mime::JSON_UTF8,
        )],
        body,
    )
        .into_response())
}
