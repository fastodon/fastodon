use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::views::layouts::helper_frame;
use crate::app::views::page;
use crate::config::content_security_policy as csp;
use crate::AppState;

pub const ENTRYPOINT: &str = "remote_interaction_helper.ts";

pub const VARY: &str = "";

pub const MAX_AGE: i64 = 300;
pub const STALE_WHILE_REVALIDATE: i64 = 30;
pub const STALE_IF_ERROR: i64 = 86_400;

pub const FRAME_OPTIONS: &str = "SAMEORIGIN";
pub const REFERRER_POLICY: &str = "no-referrer";

pub fn routes() -> Router<AppState> {
    Router::new().route("/remote_interaction_helper", get(index))
}

pub fn cache_control() -> String {
    format!(
        "max-age={MAX_AGE}, public, stale-while-revalidate={STALE_WHILE_REVALIDATE}, \
         stale-if-error={STALE_IF_ERROR}"
    )
}

pub fn policy(state: &AppState) -> String {
    use crate::app::lib::content_security_policy::Config as CspConfig;

    let rails_env = state.rails_env();
    let hosts = state.hosts();
    let config = CspConfig::from_env(&state.env, &hosts, rails_env);
    let mut policy = csp::global(
        &config,
        state.web.discovered_sso_host.as_deref(),
        &hosts.streaming_api_base_url,
    );

    policy.set("default-src", &[csp::NONE]);
    policy.set("form-action", &[csp::NONE]);

    for directive in [
        "base-uri",
        "font-src",
        "img-src",
        "style-src",
        "media-src",
        "frame-src",
        "manifest-src",
        "connect-src",
        "child-src",
        "worker-src",
    ] {
        policy.delete(directive);
    }

    policy.set("frame-ancestors", &[csp::SELF]);
    policy.set("connect-src", &[csp::HTTPS]);

    policy.build(None, &csp::NONCE_DIRECTIVES)
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    request_headers: HeaderMap,
) -> Response {
    if state.runtime.self_destruct {
        if let Err(response) = crate::app::controllers::application_controller::begin_optional(
            &state,
            peer.map(|Extension(ConnectInfo(peer))| peer),
            &request_headers,
            crate::app::controllers::application_controller::Guards {
                check_self_destruct: true,
                require_functional: false,
                update_user_sign_in: false,
                store_referrer: false,
            },
        )
        .await
        {
            return response.into_response();
        }
    }
    let header_tags = format!(
        "<meta content=\"noindex\" name=\"robots\">\n{}\n",
        page::typescript_tag(&state, ENTRYPOINT)
    );

    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&cache_control()) {
        headers.insert(axum::http::header::CACHE_CONTROL, value);
    }
    headers.insert(axum::http::header::VARY, HeaderValue::from_static(VARY));
    headers.insert("x-frame-options", HeaderValue::from_static(FRAME_OPTIONS));
    headers.insert("referrer-policy", HeaderValue::from_static(REFERRER_POLICY));
    if let Ok(value) = HeaderValue::from_str(&policy(&state)) {
        headers.insert(csp::HEADER, value);
    }

    (headers, helper_frame::render(&header_tags)).into_response()
}
