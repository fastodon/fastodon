use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::controllers_i18n;
use crate::error::{AppError, AppResult};
use crate::models::invite::Invite;
use crate::support::action_dispatch::request::HeadersEnv;
use crate::AppState;

pub const BROWSER_LIKE_ACCEPT: [&str; 2] = [",*/*", "*/*,"];

pub fn routes() -> Router<AppState> {
    Router::new().route("/invite/{invite_code}", get(dispatch))
}

pub async fn dispatch(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    env: HeadersEnv,
    segment: Path<String>,
    uri: axum::extract::OriginalUri,
    query: RawQuery,
) -> Response {
    let HeadersEnv(request_env) = &env;
    match json_request_code(&segment.0, request_env.header("accept")) {
        Some(invite_code) => show(state, env, invite_code).await.into_response(),
        None => {
            let mut response =
                crate::app::controllers::auth::registrations_controller::public_invite(
                    state, peer, headers, segment, uri, query,
                )
                .await;
            response.extensions_mut().insert(
                crate::app::controllers::concerns::api::content_security_policy::NotApiController,
            );
            response
        }
    }
}

pub async fn show(
    State(state): State<AppState>,
    HeadersEnv(env): HeadersEnv,
    invite_code: String,
) -> AppResult<Json<Value>> {
    let invite = Invite::find_by_code(state.reading(), &invite_code)
        .await?
        .ok_or(AppError::NotFound)?;

    let inviter_functional =
        crate::models::user::functional_by_id(state.reading(), invite.user_id).await?;
    let valid_for_use = crate::models::user::invite_valid_for_use(
        invite.max_uses,
        invite.uses,
        invite.expired(chrono::Utc::now().naive_utc()),
        inviter_functional,
    );

    if !valid_for_use {
        let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
        return Err(AppError::Unauthorized(
            controllers_i18n::t(&locale, "invites.invalid").to_owned(),
        ));
    }

    let mut redis = state.redis.clone();
    let registrations_mode = state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "registrations_mode")
        .await?;
    let remote_ip: std::net::IpAddr = env
        .remote_ip(&state.env)?
        .parse()
        .map_err(|_| AppError::NotPermitted)?;

    let allowed = crate::app::helpers::registrations::allowed_registration_db(
        state.reading(),
        remote_ip,
        crate::config::single_user_mode::single_user_mode(&state.env),
        crate::app::helpers::registrations::omniauth_only(crate::config::env::get(
            &state.env,
            "OMNIAUTH_ONLY",
        )),
        crate::app::helpers::registrations::registrations_open(&registrations_mode),
        Some(valid_for_use),
    )
    .await?;

    if allowed != Some(true) {
        return Err(AppError::NotPermitted);
    }

    Ok(Json(json!({
        "invite_code": invite_code,
        "instance_api_url": state.runtime.renderer.ctx.routes.api_v2_instance_url(),
    })))
}

pub fn json_request_code(segment: &str, accept: Option<&str>) -> Option<String> {
    if let Some(code) = segment.strip_suffix(".json") {
        return Some(code.to_owned());
    }
    if segment.contains('.') {
        return None;
    }
    let accept = accept?;
    if is_blank(accept) {
        return None;
    }
    if BROWSER_LIKE_ACCEPT
        .iter()
        .any(|pattern| accept.replace(' ', "").contains(pattern))
    {
        return None;
    }
    let first = accept.split(',').next()?.split(';').next()?.trim();
    (first == "application/json").then(|| segment.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_json_extension_or_a_deliberate_json_accept_reaches_the_api() {
        assert_eq!(json_request_code("abc.json", None).as_deref(), Some("abc"));
        assert_eq!(
            json_request_code("abc", Some("application/json")).as_deref(),
            Some("abc")
        );
        assert_eq!(
            json_request_code("abc", Some("application/json;q=0.9")).as_deref(),
            Some("abc")
        );
        assert_eq!(json_request_code("abc", None), None);
        assert_eq!(json_request_code("abc", Some("text/html")), None);
        assert_eq!(
            json_request_code("abc", Some("text/html,application/xhtml+xml,*/*")),
            None
        );
        assert_eq!(json_request_code("abc.html", None), None);
    }
}
