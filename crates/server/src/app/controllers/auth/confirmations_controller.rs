use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, halt, Guards, Web};
use crate::app::controllers::auth::shared::{self, Footer};
use crate::app::controllers::concerns::auth::captcha_concern as captcha;
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::views::page::{self, AuthPage, Request as PageRequest, UserChrome};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::models::concerns::user::confirmation;
use crate::support::action_dispatch::flash::{ALERT, NOTICE};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const CONTROLLER_NAME: &str = "confirmations";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/confirmation/new", get(new))
        .route("/auth/confirmation", get(show).post(create))
        .route("/auth/captcha_confirmation", post(confirm_captcha))
}

async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            check_self_destruct: false,
            require_functional: false,
            update_user_sign_in: true,
            store_referrer: true,
        },
    )
    .await
}

async fn signed_in_confirmed_user(state: &AppState, web: &Web) -> AppResult<bool> {
    let Some(current) = web.current.as_ref() else {
        return Ok(false);
    };
    if !current.user.is_confirmed() {
        return Ok(false);
    }
    let pending: Option<String> =
        sqlx::query_scalar("SELECT unconfirmed_email FROM users WHERE id=$1")
            .bind(current.user.id)
            .fetch_one(state.reading())
            .await?;
    Ok(pending.is_none_or(|value| is_blank(&value)))
}

async fn redirect_confirmed_user(state: &AppState, web: &mut Web) -> AppResult<Option<Response>> {
    if !signed_in_confirmed_user(state, web).await? {
        return Ok(None);
    }
    let approved = web
        .current
        .as_ref()
        .is_some_and(|current| current.user.approved);
    let path = if approved {
        web.routes.root_path()
    } else {
        web.routes.edit_user_registration_path()
    };
    Ok(Some(web.redirect_to(&path)))
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        if let Some(response) = redirect_confirmed_user(&state, &mut web).await? {
            return Ok(response);
        }

        let email = current_email(&state, &web).await?;
        Ok(respond_new(&state, &mut web, email.as_deref(), &[], None, false).await)
    }
    .await;
    web.respond(result)
}

async fn current_email(state: &AppState, web: &Web) -> AppResult<Option<String>> {
    let Some(current) = web.current.as_ref() else {
        return Ok(None);
    };
    let pending: Option<String> =
        sqlx::query_scalar("SELECT unconfirmed_email FROM users WHERE id=$1")
            .bind(current.user.id)
            .fetch_one(state.reading())
            .await?;
    Ok(Some(pending.unwrap_or_else(|| current.user.email.clone())))
}

pub async fn create(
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
        if let Some(response) = redirect_confirmed_user(&state, &mut web).await? {
            return Ok(response);
        }

        let email = params
            .dig(&["user", "email"])
            .and_then(crate::vendor::action_controller::to_param_string)
            .filter(|value| !is_blank(value));

        if let Some(email) = email {
            resend(&state, &email).await?;
        }

        let locale = web.locale();
        web.flash.set(
            NOTICE,
            serde_json::Value::String(
                t(&locale, "devise.confirmations.send_paranoid_instructions").to_owned(),
            ),
        );

        let path = after_resending_path(&web).await;
        let path = path?;
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

async fn after_resending_path(web: &Web) -> AppResult<String> {
    let Some(current) = web.current.as_ref() else {
        return Ok(web.routes.new_user_session_path());
    };
    if current.user.is_confirmed() && current.user.approved {
        Ok(web.routes.edit_user_registration_path())
    } else {
        Ok(web.routes.auth_setup_path())
    }
}

async fn resend(state: &AppState, email: &str) -> AppResult<()> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE lower(unconfirmed_email) = lower($1) LIMIT 1",
    )
    .bind(email)
    .fetch_optional(state.reading())
    .await?;

    let user_id = match found {
        Some(id) => Some(id),
        None => {
            sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = lower($1) LIMIT 1")
                .bind(email)
                .fetch_optional(state.reading())
                .await?
        }
    };

    let Some(user_id) = user_id else {
        return Ok(());
    };

    let mut redis = state.redis.clone();
    let _ = confirmation::resend_confirmation_instructions(
        state.writing(),
        &mut redis,
        user_id,
        &crate::models::user::mailer_locale(),
        chrono::Utc::now(),
    )
    .await?;
    Ok(())
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let query = Parameters::query_strings(raw.as_deref())?;

        let token = query.get("confirmation_token").cloned();
        let redirect_to_app = query.get("redirect_to_app").cloned();

        if let Some(response) = redirect_confirmed_user(&state, &mut web).await? {
            return Ok(response);
        }

        let bypass = captcha_user_bypass(&state, token.as_deref()).await?;
        let required = captcha::captcha_required(&state, bypass).await?;

        if required {
            return Ok(respond_captcha(
                &state,
                &mut web,
                token.as_deref(),
                redirect_to_app.as_deref(),
            )
            .await);
        }
        Ok(perform_show(
            &state,
            &mut web,
            token.as_deref(),
            redirect_to_app.as_deref(),
        )
        .await)
    }
    .await;
    web.respond(result)
}

pub async fn confirm_captcha(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let peer_ip = peer.as_ref().map(|Extension(ConnectInfo(peer))| peer.ip());
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };

    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let token = params.string("confirmation_token");
        let redirect_to_app = params.string("redirect_to_app");

        if let Some(response) = redirect_confirmed_user(&state, &mut web).await? {
            return Ok(response);
        }

        let bypass = captcha_user_bypass(&state, token.as_deref()).await?;
        let required = captcha::captcha_required(&state, bypass).await?;

        if required {
            let remote_ip = crate::support::action_dispatch::remote_ip::for_headers(
                &headers, peer_ip, &state.env,
            )
            .unwrap_or_default();
            let response = params.string(captcha::RESPONSE_PARAM).unwrap_or_default();
            if let captcha::Verification::Failed(message) =
                captcha::verify(&state, &response, &remote_ip).await
            {
                web.flash
                    .set_now(ALERT, serde_json::Value::String(message.to_owned()));
                return Ok(respond_captcha(
                    &state,
                    &mut web,
                    token.as_deref(),
                    redirect_to_app.as_deref(),
                )
                .await);
            }
        }
        Ok(perform_show(
            &state,
            &mut web,
            token.as_deref(),
            redirect_to_app.as_deref(),
        )
        .await)
    }
    .await;
    web.respond(result)
}

async fn captcha_user_bypass(state: &AppState, token: Option<&str>) -> AppResult<bool> {
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        return Ok(true);
    };
    let confirmed: Option<Option<chrono::NaiveDateTime>> =
        sqlx::query_scalar("SELECT confirmed_at FROM users WHERE confirmation_token = $1")
            .bind(token)
            .fetch_optional(state.reading())
            .await?;
    Ok(match confirmed {
        None => true,
        Some(confirmed_at) => confirmed_at.is_some(),
    })
}

struct Confirmed {
    approved: bool,
    username: String,
    application: Option<(String, Option<String>)>,
}

async fn perform_show(
    state: &AppState,
    web: &mut Web,
    token: Option<&str>,
    redirect_to_app: Option<&str>,
) -> Response {
    reset_session(web);

    let secret = match crate::config::env::presence(&state.env, "SECRET_KEY_BASE") {
        Some(secret) => secret,
        None => {
            return web.halt(crate::error::AppError::Internal(
                "missing secret".to_owned(),
            ));
        }
    };
    let mut redis = state.redis.clone();
    let registrations_mode =
        match crate::app::controllers::auth::shared::registrations_mode(state).await {
            Ok(mode) => mode,
            Err(error) => return web.halt(error),
        };
    let outcome = crate::models::user::PersistedUser::confirm_by_token(
        state.writing(),
        &mut redis,
        secret,
        token.unwrap_or_default(),
        &registrations_mode,
        crate::models::user::skip_mx_check(state.rails_env()),
        chrono::Utc::now(),
    )
    .await;

    let locale = web.locale();

    match outcome {
        Ok(Ok(user)) => {
            web.flash.set(
                NOTICE,
                serde_json::Value::String(t(&locale, "devise.confirmations.confirmed").to_owned()),
            );
            match after_confirmation_path(state, web, &user, redirect_to_app).await {
                Ok(path) => web.redirect_to(&path),
                Err(error) => web.halt(error),
            }
        }
        Ok(Err(confirmation::Error::AlreadyConfirmed)) => {
            let details = match already_confirmed_details(state, token).await {
                Ok(details) => details,
                Err(error) => return web.halt(error),
            };
            respond_new(state, web, None, &[], details.as_ref(), true).await
        }
        Ok(Err(error)) => {
            let messages = vec![error.message().to_owned()];
            respond_new(state, web, None, &messages, None, true).await
        }
        Err(error) => web.halt(error),
    }
}

fn reset_session(web: &mut Web) {
    web.rails_session.reset_preserving_values();
}

async fn already_confirmed_details(
    state: &AppState,
    token: Option<&str>,
) -> AppResult<Option<Confirmed>> {
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        return Ok(None);
    };
    let row: Option<(bool, String, Option<i64>)> = sqlx::query_as(
        "SELECT u.approved, a.username, u.created_by_application_id \
         FROM users u JOIN accounts a ON a.id = u.account_id \
         WHERE u.confirmation_token = $1",
    )
    .bind(token)
    .fetch_optional(state.reading())
    .await?;

    let Some((approved, username, application_id)) = row else {
        return Ok(None);
    };

    let application = match application_id {
        Some(id) => {
            let row: Option<(String, Option<String>)> =
                sqlx::query_as("SELECT name, redirect_uri FROM oauth_applications WHERE id = $1")
                    .bind(id)
                    .fetch_optional(state.reading())
                    .await?;
            row.map(|(name, redirect_uri)| {
                (
                    name,
                    redirect_uri.and_then(|uri| {
                        crate::app::lib::application_extension::confirmation_redirect_uri(&uri)
                    }),
                )
            })
        }
        None => None,
    };

    Ok(Some(Confirmed {
        approved,
        username,
        application,
    }))
}

async fn after_confirmation_path(
    state: &AppState,
    web: &Web,
    user: &crate::models::user::PersistedUser,
    redirect_to_app: Option<&str>,
) -> AppResult<String> {
    let wants_app = crate::vendor::active_model::truthy(redirect_to_app);
    if wants_app {
        let application: Option<Option<String>> = sqlx::query_scalar(
            "SELECT app.redirect_uri FROM users u \
             JOIN oauth_applications app ON app.id = u.created_by_application_id \
             WHERE u.id = $1",
        )
        .bind(user.id)
        .fetch_optional(state.reading())
        .await?;
        if let Some(uri) = application
            .flatten()
            .and_then(|uri| crate::app::lib::application_extension::confirmation_redirect_uri(&uri))
        {
            return Ok(uri);
        }
    }

    if web.current.is_some() {
        Ok(web.routes.web_url("start"))
    } else {
        Ok(web.routes.new_user_session_path())
    }
}

async fn respond_new(
    state: &AppState,
    web: &mut Web,
    email: Option<&str>,
    email_errors: &[String],
    already_confirmed: Option<&Confirmed>,
    unprocessable: bool,
) -> Response {
    match render_new(state, web, email, email_errors, already_confirmed).await {
        Ok(rendered) => finish_html(web, rendered, unprocessable),
        Err(error) => web.halt(error),
    }
}

async fn respond_captcha(
    state: &AppState,
    web: &mut Web,
    token: Option<&str>,
    redirect_to_app: Option<&str>,
) -> Response {
    match render_captcha(state, web, token, redirect_to_app).await {
        Ok((rendered, policy)) => {
            let mut response = axum::response::Html(rendered.body).into_response();
            if let Ok(value) = axum::http::HeaderValue::from_str(&policy) {
                response
                    .headers_mut()
                    .insert(crate::config::content_security_policy::HEADER, value);
            }
            web.finish(response)
        }
        Err(error) => web.halt(error),
    }
}

fn finish_html(web: &mut Web, rendered: page::Rendered, unprocessable: bool) -> Response {
    let mut response = rendered.into_response();
    if unprocessable {
        *response.status_mut() = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
    }
    web.finish(response)
}

async fn chrome(state: &AppState, web: &Web) -> AppResult<Option<UserChrome>> {
    match web.current.as_ref() {
        Some(current) => Ok(Some(
            UserChrome::load(state.reading(), current.user.id).await?,
        )),
        None => Ok(None),
    }
}

async fn approved_registrations(state: &AppState) -> AppResult<bool> {
    Ok(shared::registrations_mode(state).await? == "approved")
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    email: Option<&str>,
    email_errors: &[String],
    already_confirmed: Option<&Confirmed>,
) -> AppResult<page::Rendered> {
    use crate::app::views::auth::confirmations::new::{self as view, AlreadyConfirmed, New};

    let locale = web.locale();
    let token = web.csrf_token();
    let hosts = state.hosts();
    let user = chrome(state, web).await?;
    let footer = shared::footer(
        state,
        web,
        &Footer {
            locale: &locale,
            controller_name: CONTROLLER_NAME,
        },
    )
    .await?;
    let messages = error_messages::render(&locale, email_errors.len(), &[]);

    let login =
        shared::login_link_labelled(state, web, t(&locale, "auth.confirmations.login_link"));
    let app_link = already_confirmed
        .and_then(|confirmed| confirmed.application.as_ref())
        .and_then(|(name, uri)| {
            uri.as_ref().map(|uri| {
                (
                    name.clone(),
                    crate::vendor::action_view::link_to(
                        Some(&crate::vendor::action_view::Content::text(t(
                            &locale,
                            "auth.confirmations.clicking_this_link",
                        ))),
                        uri,
                        &[],
                    ),
                )
            })
        });

    let confirmed_state = already_confirmed.map(|confirmed| AlreadyConfirmed {
        approved: confirmed.approved,
        username: &confirmed.username,
        app_redirect: app_link
            .as_ref()
            .map(|(name, link)| (name.as_str(), link.as_str())),
        login_link: &login,
    });

    let body = view::render(&New {
        locale: &locale,
        url: &web.routes.user_confirmation_path(),
        authenticity_token: Some(&token),
        domain: &hosts.local_domain,
        email,
        email_errors,
        error_messages: &messages,
        signed_in: web.current.is_some(),
        already_confirmed: confirmed_state.as_ref(),
        approved_registrations: approved_registrations(state).await?,
        assets: &state.web.assets,
        links: &footer,
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = view::page_title(&locale);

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

async fn render_captcha(
    state: &AppState,
    web: &mut Web,
    confirmation_token: Option<&str>,
    redirect_to_app: Option<&str>,
) -> AppResult<(page::Rendered, String)> {
    use crate::app::views::auth::confirmations::captcha::{self as view, Captcha};

    let locale = web.locale();
    let token = web.csrf_token();
    let hosts = state.hosts();
    let user = chrome(state, web).await?;

    let contact_email = super::shared::contact_email(state).await?;

    let widget = match captcha::site_key(state) {
        Some(site_key) => captcha::render_captcha(site_key),
        None => String::new(),
    };

    let body = view::render(&Captcha {
        locale: &locale,
        url: &web.routes.auth_captcha_confirmation_url(),
        confirmation_token,
        redirect_to_app,
        captcha: &widget,
        contact_email_link: &crate::vendor::action_view::mail_to(&contact_email, &[]),
        approved_registrations: approved_registrations(state).await?,
        assets: &state.web.assets,
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = view::page_title(&locale);

    let rendered = page::render_auth(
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
    .await?;

    let policy = extended_policy(&rendered.content_security_policy);
    Ok((rendered, policy))
}

fn extended_policy(header: &str) -> String {
    let mut policy = crate::config::content_security_policy::Policy::default();
    let mut nonce = None;
    for directive in header.split("; ") {
        let mut parts = directive.split(' ');
        let Some(name) = parts.next() else {
            continue;
        };
        let mut sources: Vec<String> = parts.map(str::to_owned).collect();
        if let Some(index) = sources
            .iter()
            .position(|source| source.starts_with("'nonce-"))
        {
            let value = sources.remove(index);
            nonce = Some(
                value
                    .trim_start_matches("'nonce-")
                    .trim_end_matches('\'')
                    .to_owned(),
            );
        }
        if sources.is_empty() {
            policy.flag(name);
        } else {
            let borrowed: Vec<&str> = sources.iter().map(String::as_str).collect();
            policy.set(name, &borrowed);
        }
    }
    captcha::extend_policy(&mut policy);
    policy.build(
        nonce.as_deref(),
        &crate::config::content_security_policy::NONCE_DIRECTIVES,
    )
}
