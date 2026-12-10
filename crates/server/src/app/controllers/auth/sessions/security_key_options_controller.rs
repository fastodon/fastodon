use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::concerns::auth::two_factor_authentication_concern as two_factor;
use crate::AppState;

pub const USER_VERIFICATION: &str = "discouraged";

pub fn routes() -> Router<AppState> {
    Router::new().route("/auth/sessions/security_key_options", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards {
            check_self_destruct: false,
            require_functional: false,
            update_user_sign_in: false,
            store_referrer: false,
        },
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };

    match perform(&state, &mut web).await {
        Ok(response) => web.finish(response),
        Err(error) => web.halt(error),
    }
}

async fn perform(state: &AppState, web: &mut Web) -> crate::error::AppResult<Response> {
    let locale = web.locale();

    let Some(user_id) = two_factor::attempt_user_id(&web.rails_session) else {
        return Ok(not_enabled(&locale));
    };

    let external_ids: Vec<String> = sqlx::query_scalar(
        "SELECT external_id FROM webauthn_credentials WHERE user_id = $1 ORDER BY id",
    )
    .bind(user_id)
    .fetch_all(state.reading())
    .await?;

    if external_ids.is_empty() {
        return Ok(not_enabled(&locale));
    }

    let options = crate::vendor::webauthn::options_for_get(external_ids, Some(USER_VERIFICATION));
    web.rails_session.set(
        two_factor::WEBAUTHN_CHALLENGE,
        serde_json::Value::String(options.challenge.clone()),
    );

    Ok((StatusCode::OK, axum::Json(options.as_json())).into_response())
}

fn not_enabled(locale: &str) -> Response {
    let body = serde_json::json!({
        "error": crate::app::views::views_i18n::t(locale, "webauthn_credentials.not_enabled"),
    });
    (StatusCode::UNAUTHORIZED, axum::Json(body)).into_response()
}
