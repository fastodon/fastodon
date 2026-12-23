use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, halt, Guards, Web};
use crate::app::views::auth::setup::show::{self, Show};
use crate::app::views::page::{self, AuthPage, Request as PageRequest, UserChrome};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::models::concerns::user::confirmation;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const CONTROLLER_NAME: &str = "setup";

pub const SIGN_UP_ENTRYPOINT: &str = "sign_up.ts";

pub fn routes() -> Router<AppState> {
    Router::new().route("/auth/setup", get(show).put(update).patch(update))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    if let Some(response) = require_unconfirmed_or_pending(&mut web) {
        return response;
    }
    let email = current_email(&web);
    respond(&state, &mut web, &email, &[]).await
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };

    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        if let Some(response) = require_unconfirmed_or_pending(&mut web) {
            return Ok(response);
        }

        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };

        let submitted = params
            .dig(&["user", "email"])
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let Some(new_email) = submitted else {
            return Ok(halt(
                &state,
                crate::vendor::action_controller::parameter_missing("user"),
                web.cookie.as_deref(),
            ));
        };

        let locale = web.locale();
        let mut redis = state.redis.clone();
        let now = chrono::Utc::now();
        let confirmed = current.user.is_confirmed();
        let email_changed = new_email != current.user.email;

        let mut errors = confirmation::validate_email_change(
            state.writing(),
            &state.env,
            current.user.id,
            &new_email,
            email_changed,
            confirmed,
        )
        .await?;

        if errors.is_empty()
            && email_changed
            && !crate::models::user::skip_mx_check(state.rails_env())
        {
            let attempt_ip: Option<String> =
                sqlx::query_scalar("SELECT host(sign_up_ip) FROM users WHERE id=$1")
                    .bind(current.user.id)
                    .fetch_one(state.reading())
                    .await?;
            if let Some(message) = confirmation::validate_email_mx(
                state.reading(),
                &new_email,
                confirmation::MxContext {
                    redis: &mut redis,
                    allowlist: crate::config::env::get(&state.env, "EMAIL_DOMAIN_ALLOWLIST")
                        .unwrap_or_default(),
                    attempt_ip: attempt_ip.as_deref(),
                    now,
                },
            )
            .await?
            {
                errors.push(message.to_owned())
            }
        }

        if !errors.is_empty() {
            return Ok(respond(&state, &mut web, &new_email, &errors).await);
        }

        let Some(confirmation_state) = confirmation::load(state.writing(), current.user.id).await?
        else {
            return Err(crate::error::AppError::NotFound);
        };

        let update = confirmation::update_email(
            state.writing(),
            &confirmation_state,
            &current.user.email,
            &new_email,
            now,
        )
        .await?;
        // Devise's reconfirmable callbacks; an unconfirmed user gets the instructions below.
        if update.postponed {
            use crate::app::workers::user_mail_delivery::{enqueue, Action};
            let mailer_locale = crate::models::user::mailer_locale();
            enqueue(
                &mut redis,
                current.user.id,
                Action::EmailChanged,
                &mailer_locale,
                None,
            )
            .await?;
            if let (true, Some(token)) = (confirmed, update.token) {
                enqueue(
                    &mut redis,
                    current.user.id,
                    Action::ConfirmationInstructions { token },
                    &mailer_locale,
                    None,
                )
                .await?;
            }
        }

        if !confirmed {
            let _ = confirmation::resend_confirmation_instructions(
                state.writing(),
                &mut redis,
                current.user.id,
                &locale,
                now,
            )
            .await?;
        }

        web.flash.set(
            crate::support::action_dispatch::flash::NOTICE,
            serde_json::Value::String(
                t(&locale, "auth.setup.new_confirmation_instructions_sent").to_owned(),
            ),
        );
        let path = web.routes.auth_setup_path();
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    let mut web = begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            check_self_destruct: true,
            require_functional: false,
            update_user_sign_in: true,
            store_referrer: false,
        },
    )
    .await?;
    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return Err(web.redirect_to(&path).into());
    }
    Ok(web)
}

fn require_unconfirmed_or_pending(web: &mut Web) -> Option<Response> {
    let current = web.current.as_ref()?;
    if current.user.is_confirmed() && current.user.approved {
        let path = web.routes.root_path();
        return Some(web.redirect_to(&path));
    }
    None
}

fn current_email(web: &Web) -> String {
    web.current
        .as_ref()
        .map(|current| current.user.email.clone())
        .unwrap_or_default()
}

async fn respond(state: &AppState, web: &mut Web, email: &str, errors: &[String]) -> Response {
    match render_show(state, web, email, errors).await {
        Ok(rendered) => web.finish(rendered.into_response()),
        Err(error) => web.halt(error),
    }
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    email: &str,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let user = match web.current.as_ref() {
        Some(current) => Some(UserChrome::load(state.reading(), current.user.id).await?),
        None => None,
    };
    let token = web.csrf_token();
    let hosts = state.hosts();

    let approved_registrations = crate::app::helpers::registrations::approved_registrations(
        &super::shared::registrations_mode(state).await?,
    );

    let messages = error_messages::render(&locale, errors.len(), &[]);
    let sign_up_tag = page::typescript_tag(state, SIGN_UP_ENTRYPOINT);

    let user_id = web
        .current
        .as_ref()
        .map(|current| current.user.id)
        .ok_or_else(|| crate::error::AppError::Internal("missing user".to_owned()))?;

    let (disabled, confirmed, confirmation_sent): (bool, bool, bool) = sqlx::query_as(
        "SELECT disabled,confirmed_at IS NOT NULL,confirmation_sent_at IS NOT NULL \
         FROM users WHERE id=$1",
    )
    .bind(user_id)
    .fetch_one(state.reading())
    .await?;
    // `User#mails_disabled?`.
    let mails_disabled = disabled && !confirmed && !confirmation_sent;

    let body = show::render(&Show {
        locale: &locale,
        user_id,
        url: &web.routes.auth_setup_path(),
        authenticity_token: Some(&token),
        email,
        mails_disabled,
        email_errors: errors,
        error_messages: &messages,
        approved_registrations,
        assets: &state.web.assets,
        sign_up_tag: &sign_up_tag,
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = show::page_title(&locale, mails_disabled);

    page::render_auth(
        state,
        &PageRequest {
            locale: &locale,
            user: user.as_ref(),
            csrf_token: Some(&token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
        &AuthPage {
            page_title: Some(&page_title),
            body: &body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: None,
        },
    )
    .await
}
