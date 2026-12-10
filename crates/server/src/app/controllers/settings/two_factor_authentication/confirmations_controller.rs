use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::application_controller::Web;
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_html, finish_page, finish_redirect,
};
use crate::app::controllers::settings::two_factor_authentication::otp_authentication_controller::{
    NEW_OTP_SECRET_KEY, OTP_PATH,
};
use crate::app::controllers::settings::two_factor_authentication::recovery_codes_controller;
use crate::app::controllers::settings::two_factor_authentication_methods_controller as methods;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::two_factor_authentication::confirmations::new::{
    self as new_view, New,
};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const NEW_PATH: &str = "/settings/two_factor_authentication/confirmation/new";
pub const CONFIRMATION_PATH: &str = "/settings/two_factor_authentication/confirmation";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(NEW_PATH, get(new))
        .route(CONFIRMATION_PATH, post(create))
}

pub async fn new(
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
        let query = Parameters::query_strings(raw.as_deref())?;
        if let Some(response) = methods::challenge(
            &state,
            &mut web,
            &Parameters::default(),
            &query,
            NEW_PATH,
            "get",
        )
        .await?
        {
            return Ok(response);
        }
        if secret(&web).is_none() {
            return Ok(finish_redirect(&mut web, OTP_PATH));
        }
        let rendered = render_new(&state, &mut web, &query).await?;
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
            methods::challenge(&state, &mut web, &params, &query, CONFIRMATION_PATH, "post").await?
        {
            return Ok(response);
        }
        let Some(secret) = secret(&web).map(str::to_owned) else {
            return Ok(finish_redirect(&mut web, OTP_PATH));
        };
        params.require("form_two_factor_confirmation")?;
        let code = params
            .dig(&["form_two_factor_confirmation", "otp_attempt"])
            .and_then(crate::vendor::action_controller::to_param_string)
            .unwrap_or_default()
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect::<String>();
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let user =
            crate::models::user::PersistedUser::find(state.reading(), current.user.id).await?;
        let Some(encryption) =
            crate::vendor::active_record_encryption::Config::from_env(&state.env)
        else {
            return Ok(finish_error(
                &mut web,
                AppError::Internal("missing active record encryption configuration".to_owned()),
            ));
        };
        let rails_env = state.rails_env();
        let enabled = match user
            .enable_two_factor(
                state.writing(),
                &encryption,
                &secret,
                &code,
                chrono::Utc::now().timestamp(),
                crate::vendor::devise::stretches(rails_env),
            )
            .await?
        {
            Some(enabled) => enabled,
            None => {
                let locale = web.locale();
                web.flash.set_now(
                    "alert",
                    serde_json::Value::String(
                        t(&locale, "otp_authentication.wrong_code").to_owned(),
                    ),
                );
                let rendered = render_new(&state, &mut web, &query).await;
                return Ok(finish_page(&mut web, rendered));
            }
        };
        let locale = web.locale();
        let mut redis = state.redis.clone();
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            current.user.id,
            crate::app::workers::user_mail_delivery::Action::TwoFactorEnabled,
            &locale,
            None,
        )
        .await?;
        web.rails_session.delete(NEW_OTP_SECRET_KEY);
        // Recovery codes are shown only when new ones were made; `flash.now` does not survive
        // the redirect.
        let Some(codes) = enabled.recovery_codes else {
            return Ok(finish_redirect(&mut web, methods::METHODS_PATH));
        };
        web.flash.set_now(
            "notice",
            serde_json::Value::String(
                t(&locale, "two_factor_authentication.enabled_success").to_owned(),
            ),
        );
        let rendered =
            recovery_codes_controller::render_index(&state, &mut web, &codes, &query).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

fn secret(web: &Web) -> Option<&str> {
    web.rails_session
        .get_str(NEW_OTP_SECRET_KEY)
        .filter(|value| !is_blank(value))
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let secret = secret(web)
        .ok_or_else(|| AppError::Internal("missing OTP secret".to_owned()))?
        .to_owned();
    let locale = web.locale();
    let hosts = state.hosts();
    let provision_url = provisioning_uri(&current.user.email, &secret, &hosts.local_domain);
    let qrcode = crate::vendor::rqrcode::as_svg(&provision_url)
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let token = web.csrf_token();
    let body = new_view::render(&New {
        locale: &locale,
        secret: &secret,
        qrcode: &qrcode,
        oauth: query.get("oauth").map(String::as_str),
        action_path: CONFIRMATION_PATH,
        authenticity_token: Some(&token),
    });
    let title = new_view::page_title(&locale);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: NEW_PATH.to_owned(),
        },
    )
    .await
}

fn provisioning_uri(account: &str, secret: &str, local_domain: &str) -> String {
    let issuer = local_domain.trim().replace(':', "_");
    let account = account.trim_end().replace(':', "_");
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}",
        url_encode(&issuer),
        url_encode(&account),
        url_encode(secret),
        url_encode(&issuer)
    )
}

fn url_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut encoded, byte);
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provisioning_uri_matches_rotp_escaping_and_normalization() {
        assert_eq!(
            provisioning_uri("alice+tag:work@example.com  ", "ABC234", "social:443"),
            "otpauth://totp/social_443:alice%2Btag_work%40example.com?secret=ABC234&issuer=social_443"
        );
    }
}
