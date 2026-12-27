use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::app::serializers::node_info;
use crate::error::AppResult;
use crate::AppState;

pub const INDEX_CACHE_KEY: &str = "well_known/node_info/index";
pub const SHOW_CACHE_KEY: &str = "well_known/node_info/show";
pub const INDEX_EXPIRES_IN: i64 = 3 * 24 * 60 * 60;
pub const SHOW_EXPIRES_IN: i64 = 30 * 60;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/.well-known/nodeinfo", get(index))
        .route("/nodeinfo/2.0", get(show))
}

fn respond(body: String, expires_in: i64) -> Response {
    (
        [
            (
                CONTENT_TYPE,
                crate::support::action_dispatch::mime::JSON_UTF8.to_owned(),
            ),
            (
                CACHE_CONTROL,
                crate::vendor::action_controller::cache_control(Some(expires_in), true, false),
            ),
        ],
        body,
    )
        .into_response()
}

async fn render_with_cache<F, Fut>(
    redis: &mut redis::aio::ConnectionManager,
    key: &str,
    expires_in: i64,
    render: F,
) -> AppResult<Response>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = AppResult<String>>,
{
    let body = crate::app::controllers::concerns::cache_concern::render_with_cache(
        redis, key, expires_in, render,
    )
    .await?;
    Ok(respond(body, expires_in))
}

pub async fn index(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    render_with_cache(&mut redis, INDEX_CACHE_KEY, INDEX_EXPIRES_IN, || async {
        let renderer = crate::app::lib::inline_renderer::Renderer::shared();
        let document = node_info::discovery(&renderer.ctx.routes.nodeinfo_schema_url());
        Ok(document.to_string())
    })
    .await
}

pub async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let pool = state.writing().clone();
    render_with_cache(&mut redis, SHOW_CACHE_KEY, SHOW_EXPIRES_IN, || async move {
        let mut redis = state.redis.clone();
        let env = crate::config::env::process();

        let mut settings = Vec::new();
        for var in ["registrations_mode", "site_title", "site_short_description"] {
            settings.push(
                state
                    .runtime
                    .settings
                    .read_string(&pool, &mut redis, var)
                    .await?,
            );
        }

        let mut opt_ins = [false; 2];
        for (index, var) in ["opt_in_server_directory", "opt_in_server_recommendation"]
            .into_iter()
            .enumerate()
        {
            opt_ins[index] = state
                .runtime
                .settings
                .read_bool(&pool, &mut redis, var)
                .await?;
        }

        let now = chrono::Utc::now();
        let record = node_info::NodeInfo {
            software_version: crate::support::version::to_s_from_env(env),
            usage: node_info::Usage {
                users_total: crate::app::presenters::instance_presenter::user_count(
                    &pool, &mut redis,
                )
                .await?,
                active_month: crate::app::presenters::instance_presenter::active_user_count(
                    &mut redis, 4, now,
                )
                .await?,
                active_halfyear: crate::app::presenters::instance_presenter::active_user_count(
                    &mut redis, 24, now,
                )
                .await?,
                local_posts: crate::app::presenters::instance_presenter::status_count(
                    &pool, &mut redis,
                )
                .await?,
            },
            open_registrations: node_info::open_registrations(
                &settings[0],
                crate::config::single_user_mode::single_user_mode(env),
            ),
            node_name: settings[1].clone(),
            node_description: settings[2].clone(),
            opt_in_server_directory: opt_ins[0],
            opt_in_server_recommendation: opt_ins[1],
        };
        Ok(node_info::document(&record).to_string())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_control_headers_match_the_rails_expires_in() {
        assert_eq!(
            crate::vendor::action_controller::cache_control(Some(INDEX_EXPIRES_IN), true, false),
            "max-age=259200, public"
        );
        assert_eq!(
            crate::vendor::action_controller::cache_control(Some(SHOW_EXPIRES_IN), true, false),
            "max-age=1800, public"
        );
    }

    #[test]
    fn the_cache_keys_match_the_controller_action_pairs() {
        assert_eq!(INDEX_CACHE_KEY, "well_known/node_info/index");
        assert_eq!(SHOW_CACHE_KEY, "well_known/node_info/show");
    }
}
