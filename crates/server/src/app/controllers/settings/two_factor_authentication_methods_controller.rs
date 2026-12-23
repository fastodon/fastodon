use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{Guards, Web};
use crate::app::controllers::concerns::challengable_concern as challengable;
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_html, finish_redirect,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::two_factor_authentication_methods::index::{
    self as index_view, Index,
};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const METHODS_PATH: &str = "/settings/two_factor_authentication_methods";

pub const DISABLE_PATH: &str = "/settings/two_factor_authentication_methods/disable";

pub const OTP_PATH: &str = "/settings/otp_authentication";

pub const WEBAUTHN_PATH: &str = "/settings/security_keys";

pub const NEW_WEBAUTHN_PATH: &str = "/settings/security_keys/new";

pub const RECOVERY_CODES_PATH: &str = "/settings/two_factor_authentication/recovery_codes";

pub const GUARDS: Guards = Guards {
    check_self_destruct: false,
    require_functional: false,
    update_user_sign_in: true,
    store_referrer: false,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(METHODS_PATH, get(index))
        .route(DISABLE_PATH, axum::routing::post(disable))
}

/// The current user's second factors, read fresh (the session's copy predates any change).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecondFactors {
    /// `otp_enabled?`.
    pub otp: bool,
    /// `webauthn_enabled?`.
    pub webauthn: bool,
    /// `otp_backup_codes.present?`.
    pub recovery_codes: bool,
}

impl SecondFactors {
    /// `two_factor_enabled?`.
    pub fn enabled(self) -> bool {
        self.otp || self.webauthn
    }
}

pub async fn second_factors(state: &AppState, web: &Web) -> AppResult<SecondFactors> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let (otp, webauthn, recovery_codes): (bool, bool, bool) = sqlx::query_as(
        "SELECT otp_required_for_login, \
         EXISTS(SELECT 1 FROM webauthn_credentials WHERE user_id = users.id), \
         COALESCE(cardinality(otp_backup_codes), 0) > 0 \
         FROM users WHERE id = $1",
    )
    .bind(current.user.id)
    .fetch_one(state.reading())
    .await?;
    Ok(SecondFactors {
        otp,
        webauthn,
        recovery_codes,
    })
}

pub async fn otp_enabled(state: &AppState, web: &Web) -> AppResult<bool> {
    Ok(second_factors(state, web).await?.otp)
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let rendered = render_index(&state, &mut web).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

pub fn otp_path(query: &HashMap<String, String>) -> String {
    match query.get("oauth") {
        Some(value) => {
            crate::config::routes::with_query(OTP_PATH, &[("oauth", Some(value.clone()))])
        }
        None => OTP_PATH.to_owned(),
    }
}

pub async fn disable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let query = params.strings();
        if let Some(response) =
            challenge(&state, &mut web, &params, &query, METHODS_PATH, "post").await?
        {
            return Ok(response);
        }
        // `require_two_factor_enabled`.
        if !second_factors(&state, &web).await?.enabled() {
            return Ok(finish_redirect(&mut web, &otp_path(&query)));
        }

        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let user =
            crate::models::user::PersistedUser::find(state.reading(), current.user.id).await?;
        user.disable_two_factor(state.writing()).await?;

        let locale = web.locale();
        let mut redis = state.redis.clone();
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            current.user.id,
            crate::app::workers::user_mail_delivery::Action::TwoFactorDisabled,
            &locale,
            None,
        )
        .await?;

        web.flash.set(
            "notice",
            serde_json::Value::String(
                t(&locale, "two_factor_authentication.disabled_success").to_owned(),
            ),
        );
        Ok(finish_redirect(&mut web, METHODS_PATH))
    }
    .await;
    web.respond(result)
}

/// `require_challenge!`; `request_method` is the challenged request's, which the challenge form
/// re-submits with (a GET posts to the challenge path instead).
pub async fn challenge(
    state: &AppState,
    web: &mut Web,
    params: &Parameters,
    query: &HashMap<String, String>,
    return_path: &str,
    request_method: &str,
) -> AppResult<Option<Response>> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let submitted = params
        .dig(&["form_challenge", "current_password"])
        .and_then(crate::vendor::action_controller::to_param_string);
    let matches = match submitted.as_deref() {
        Some(password) => {
            crate::vendor::devise::compare_detached(
                &current.user.encrypted_password,
                password,
                None,
            )
            .await
        }
        None => false,
    };
    let present = params.get("form_challenge").is_some();
    let outcome = challengable::require_challenge(
        &mut web.rails_session,
        &current.user.encrypted_password,
        present.then_some(submitted.as_deref().unwrap_or_default()),
        matches,
        chrono::Utc::now(),
    );

    match outcome {
        challengable::Challenge::Skip | challengable::Challenge::Passed => Ok(None),
        challengable::Challenge::Render { invalid } => {
            let locale = web.locale();
            if invalid {
                web.flash.set_now(
                    crate::support::action_dispatch::flash::ALERT,
                    serde_json::Value::String(t(&locale, "challenge.invalid_password").to_owned()),
                );
            }
            let oauth = query.contains_key("oauth");
            let return_path = match query.get("oauth") {
                Some(value) => crate::config::routes::with_query(
                    return_path,
                    &[("oauth", Some(value.clone()))],
                ),
                None => return_path.to_owned(),
            };
            // `request.url`: where the challenge returns once passed.
            let return_to = format!("{}{return_path}", web.routes.base());
            let rendered = crate::app::controllers::auth::challenges_controller::render_challenge(
                state,
                web,
                &locale,
                Some(&return_to),
                oauth,
                request_method,
            )
            .await?;
            let response = rendered.into_response();
            Ok(Some(web.finish(response)))
        }
    }
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let hosts = state.hosts();
    // `site_hostname`: the local domain's display host.
    let site_hostname = crate::app::helpers::instance_helper::site_hostname(&hosts.local_domain)
        .unwrap_or_default();

    let factors = second_factors(state, web).await?;
    let link = |icon: &str, key: &str, path: &str, options: &[(&str, &str)]| {
        crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            icon,
            t(&locale, key),
            path,
            options,
        )
    };
    let otp_links = if factors.otp {
        vec![
            link(
                "edit",
                "two_factor_authentication.edit",
                OTP_PATH,
                &[("method", "get")],
            ),
            link(
                "delete",
                "otp_authentication.delete",
                OTP_PATH,
                &[
                    ("method", "delete"),
                    (
                        "data-confirm",
                        t(&locale, "otp_authentication.delete_confirmation"),
                    ),
                ],
            ),
        ]
    } else {
        vec![link(
            "add",
            "two_factor_authentication.add",
            OTP_PATH,
            &[("method", "get")],
        )]
    };
    let webauthn_link = if factors.webauthn {
        link(
            "edit",
            "two_factor_authentication.edit",
            WEBAUTHN_PATH,
            &[("method", "get")],
        )
    } else {
        link(
            "key",
            "two_factor_authentication.add",
            NEW_WEBAUTHN_PATH,
            &[("method", "get")],
        )
    };

    let require_2fa = current.role.require_2fa;
    let body = index_view::render(&Index {
        locale: &locale,
        two_factor_enabled: factors.enabled(),
        require_2fa,
        domain: &site_hostname,
        assets: &state.web.assets,
        otp_links: &otp_links,
        webauthn_link: &webauthn_link,
        has_recovery_codes: factors.recovery_codes,
        recovery_codes_path: RECOVERY_CODES_PATH,
    });
    let title = index_view::page_title(&locale);
    let actions =
        index_view::heading_actions(&locale, factors.enabled(), require_2fa, DISABLE_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: actions.as_deref(),
            body: &body,
            current_path: METHODS_PATH.to_owned(),
        },
    )
    .await
}
