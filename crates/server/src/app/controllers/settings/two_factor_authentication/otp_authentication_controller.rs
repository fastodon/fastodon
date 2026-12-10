use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::Web;
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_html, finish_redirect,
};
use crate::app::controllers::settings::two_factor_authentication_methods_controller as methods;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::two_factor_authentication::otp_authentication::show::{
    self as show_view, Show,
};
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const OTP_PATH: &str = "/settings/otp_authentication";

pub const NEW_CONFIRMATION_PATH: &str = "/settings/two_factor_authentication/confirmation/new";

pub const NEW_OTP_SECRET_KEY: &str = "new_otp_secret";

pub fn routes() -> Router<AppState> {
    Router::new().route(OTP_PATH, get(show).post(create).delete(destroy))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, methods::GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        if methods::otp_enabled(&state, &web).await? {
            return Ok(finish_redirect(&mut web, methods::METHODS_PATH));
        }
        let query = Parameters::query_strings(raw.as_deref())?;
        let rendered = render_show(&state, &mut web, &methods::otp_path(&query)).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, methods::GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let query = params.strings();
        if let Some(response) =
            methods::challenge(&state, &mut web, &params, &query, OTP_PATH, "post").await?
        {
            return Ok(response);
        }

        let secret = crate::vendor::rotp::base32_random(crate::vendor::devise::OTP_SECRET_LENGTH);
        web.rails_session
            .set(NEW_OTP_SECRET_KEY, serde_json::Value::String(secret));

        let path = match query.get("oauth") {
            Some(value) => crate::config::routes::with_query(
                NEW_CONFIRMATION_PATH,
                &[("oauth", Some(value.clone()))],
            ),
            None => NEW_CONFIRMATION_PATH.to_owned(),
        };
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    web.respond(result)
}

/// `destroy`: with a security key left only OTP is turned off; otherwise two-factor
/// authentication is disabled altogether.
pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, methods::GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let query = params.strings();
        // `verify_otp_enabled` runs before `require_challenge!`.
        let factors = methods::second_factors(&state, &web).await?;
        if !factors.otp {
            return Ok(finish_redirect(&mut web, methods::METHODS_PATH));
        }
        if let Some(response) =
            methods::challenge(&state, &mut web, &params, &query, OTP_PATH, "delete").await?
        {
            return Ok(response);
        }

        let current = web
            .current
            .clone()
            .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
        let user =
            crate::models::user::PersistedUser::find(state.reading(), current.user.id).await?;
        if factors.webauthn {
            user.disable_otp_login(state.writing()).await?;
        } else {
            user.disable_two_factor(state.writing()).await?;
            crate::app::workers::user_mail_delivery::enqueue(
                &mut state.redis.clone(),
                current.user.id,
                crate::app::workers::user_mail_delivery::Action::TwoFactorDisabled,
                &web.locale(),
                None,
            )
            .await?;
        }
        Ok(finish_redirect(&mut web, methods::METHODS_PATH))
    }
    .await;
    web.respond(result)
}

/// `setup_path` is `settings_otp_authentication_path(params.permit(:oauth))`.
async fn render_show(
    state: &AppState,
    web: &mut Web,
    setup_path: &str,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let hosts = state.hosts();
    // `site_hostname`: the local domain's display host.
    let site_hostname = crate::app::helpers::instance_helper::site_hostname(&hosts.local_domain)
        .unwrap_or_default();

    let body = show_view::render(&Show {
        locale: &locale,
        require_2fa: current.role.require_2fa,
        domain: &site_hostname,
        setup_path,
    });
    let title = show_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: OTP_PATH.to_owned(),
        },
    )
    .await
}
