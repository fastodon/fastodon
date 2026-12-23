use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, halt, Guards, Web};
use crate::app::controllers::auth::shared::{self, Footer};
use crate::app::controllers::settings::base_controller::finish_html;
use crate::app::views::page::{self, AuthPage, Request as PageRequest, UserChrome};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::support::action_dispatch::flash::{ALERT, NOTICE};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const CONTROLLER_NAME: &str = "passwords";

pub const RESET_PASSWORD_TOKEN: &str = "reset_password_token";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/password/new", get(new))
        .route("/auth/password/edit", get(edit))
        .route("/auth/password", post(create).put(update).patch(update))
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
            check_self_destruct: false,
            require_functional: false,
            update_user_sign_in: true,
            store_referrer: true,
        },
    )
    .await?;

    if web.current.is_some() {
        let locale = web.locale();
        web.flash.set(
            ALERT,
            serde_json::Value::String(
                t(&locale, "devise.failure.already_authenticated").to_owned(),
            ),
        );
        let path = web.routes.root_path();
        return Err(web.redirect_to(&path).into());
    }

    Ok(web)
}

fn user_entry(attribute: &str, kind: &str) -> String {
    crate::app::lib::validation_error_formatter::Entry::new(
        crate::models::user::MODEL_NAME,
        attribute,
        kind,
    )
    .full_message(&crate::app::lib::validation_error_formatter::current_locale())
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
    respond_new(&state, &mut web, None, &[]).await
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
        let email = params
            .dig(&["user", "email"])
            .and_then(crate::vendor::action_controller::to_param_string)
            .filter(|value| !is_blank(value));

        if let Some(email) = email {
            send_instructions(&state, &email).await?;
        }

        let locale = web.locale();
        web.flash.set(
            NOTICE,
            serde_json::Value::String(
                t(&locale, "devise.passwords.send_paranoid_instructions").to_owned(),
            ),
        );
        let path = web.routes.new_user_session_path();
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

async fn send_instructions(state: &AppState, email: &str) -> AppResult<()> {
    let Some(user) = crate::app::controllers::auth::sessions_controller::find_for_authentication(
        state.reading(),
        email,
    )
    .await?
    else {
        return Ok(());
    };
    let mut redis = state.redis.clone();
    let secret = crate::config::env::presence(&state.env, "SECRET_KEY_BASE")
        .ok_or_else(|| crate::error::AppError::Internal("missing secret".to_owned()))?;
    user.send_reset_password_instructions(state.writing(), &mut redis, secret)
        .await?;
    Ok(())
}

pub async fn edit(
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

        let locale = web.locale();
        let token = query
            .get(RESET_PASSWORD_TOKEN)
            .map(String::as_str)
            .filter(|value| !is_blank(value));

        let Some(token) = token else {
            web.flash.set(
                ALERT,
                serde_json::Value::String(t(&locale, "devise.passwords.no_token").to_owned()),
            );
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };

        match find_by_reset_password_token(&state, token).await? {
            Some(_) => {}
            None => {
                web.flash.set(
                    "error",
                    serde_json::Value::String(
                        t(&locale, "auth.invalid_reset_password_token").to_owned(),
                    ),
                );
                let path = web.routes.new_user_password_path();
                return Ok(web.redirect_to(&path));
            }
        }
        Ok(respond_edit(&state, &mut web, Some(token), &Errors::default(), false).await)
    }
    .await;
    web.respond(result)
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
        let field = |name: &str| {
            params
                .dig(&["user", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        let token = field(RESET_PASSWORD_TOKEN);
        let password = field("password");
        let confirmation = field("password_confirmation");
        Ok(
            match reset_password_by_token(
                &state,
                token.as_deref(),
                password.as_deref(),
                confirmation.as_deref(),
            )
            .await
            {
                Ok(Outcome::Reset(user_id)) => {
                    revoke_everything(&state, user_id).await?;
                    let locale = web.locale();
                    web.flash.set(
                        NOTICE,
                        serde_json::Value::String(
                            t(&locale, "devise.passwords.updated_not_active").to_owned(),
                        ),
                    );
                    let path = web.routes.new_user_session_path();
                    web.redirect_to(&path)
                }
                Ok(Outcome::Invalid(errors, has_encrypted_password)) => {
                    super::shared::devise_error_status(
                        respond_edit(
                            &state,
                            &mut web,
                            token.as_deref(),
                            &errors,
                            has_encrypted_password,
                        )
                        .await,
                    )
                }
                Err(error) => web.halt(error),
            },
        )
    }
    .await;
    web.respond(result)
}

#[derive(Default)]
pub struct Errors {
    pub token: Vec<String>,
    pub password: Vec<String>,
    pub password_confirmation: Vec<String>,
    pub base: Vec<String>,
}

impl Errors {
    pub fn count(&self) -> usize {
        self.token.len() + self.password.len() + self.password_confirmation.len() + self.base.len()
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }
}

pub enum Outcome {
    Reset(i64),
    Invalid(Errors, bool),
}

struct Recoverable {
    id: i64,
    encrypted_password: String,
    reset_password_sent_at: Option<chrono::NaiveDateTime>,
}

async fn find_by_reset_password_token(
    state: &AppState,
    token: &str,
) -> AppResult<Option<Recoverable>> {
    let secret = crate::config::env::presence(&state.env, "SECRET_KEY_BASE")
        .ok_or_else(|| crate::error::AppError::Internal("missing secret".to_owned()))?;
    let key = crate::vendor::devise::token_key(secret, RESET_PASSWORD_TOKEN);
    let digest = crate::vendor::devise::token_digest(&key, token);

    let row: Option<(i64, String, Option<chrono::NaiveDateTime>)> = sqlx::query_as(
        "SELECT id, encrypted_password, reset_password_sent_at \
             FROM users WHERE reset_password_token = $1 LIMIT 1",
    )
    .bind(&digest)
    .fetch_optional(state.reading())
    .await?;

    Ok(row.map(
        |(id, encrypted_password, reset_password_sent_at)| Recoverable {
            id,
            encrypted_password,
            reset_password_sent_at,
        },
    ))
}

async fn reset_password_by_token(
    state: &AppState,
    token: Option<&str>,
    password: Option<&str>,
    confirmation: Option<&str>,
) -> AppResult<Outcome> {
    let mut errors = Errors::default();

    let token = token.filter(|value| !is_blank(value));
    let Some(token) = token else {
        errors
            .token
            .push(user_entry("reset_password_token", "blank"));
        return Ok(Outcome::Invalid(errors, false));
    };

    let Some(recoverable) = find_by_reset_password_token(state, token).await? else {
        errors
            .token
            .push("Reset password token is invalid".to_owned());
        return Ok(Outcome::Invalid(errors, false));
    };

    let now = chrono::Utc::now();
    if !crate::vendor::devise::reset_password_period_valid(
        recoverable
            .reset_password_sent_at
            .map(|at| at.and_utc().timestamp()),
        now.timestamp(),
    ) {
        errors
            .token
            .push("Reset password token has expired, please request a new one".to_owned());
        return Ok(Outcome::Invalid(errors, true));
    }

    if is_blank(&recoverable.encrypted_password) {
        return Ok(Outcome::Invalid(errors, false));
    }

    let password = password.unwrap_or_default();
    if is_blank(password) {
        errors.password.push(user_entry("password", "blank"));
        return Ok(Outcome::Invalid(errors, true));
    }

    if confirmation.is_some_and(|value| value != password) {
        errors.password_confirmation.push(
            crate::app::lib::validation_error_formatter::Entry::new(
                crate::models::user::MODEL_NAME,
                "password_confirmation",
                "confirmation",
            )
            .attribute_of(crate::models::user::MODEL_NAME, "password")
            .full_message(&crate::app::lib::validation_error_formatter::current_locale()),
        );
    }

    let length = password.chars().count();
    if length < crate::vendor::devise::PASSWORD_MIN_LENGTH {
        errors.password.push(
            crate::app::lib::validation_error_formatter::Entry::new(
                crate::models::user::MODEL_NAME,
                "password",
                "too_short",
            )
            .counting(crate::vendor::devise::PASSWORD_MIN_LENGTH as i64)
            .full_message(&crate::app::lib::validation_error_formatter::current_locale()),
        );
    } else if length > crate::vendor::devise::PASSWORD_MAX_LENGTH {
        errors.password.push(
            crate::app::lib::validation_error_formatter::Entry::new(
                crate::models::user::MODEL_NAME,
                "password",
                "too_long",
            )
            .counting(crate::vendor::devise::PASSWORD_MAX_LENGTH as i64)
            .full_message(&crate::app::lib::validation_error_formatter::current_locale()),
        );
    }

    if !errors.is_empty() {
        return Ok(Outcome::Invalid(errors, true));
    }

    let digest = crate::vendor::devise::digest_detached(
        password,
        None,
        crate::vendor::devise::stretches(state.rails_env()),
    )
    .await
    .map_err(|_| crate::error::AppError::Internal("password digest".to_owned()))?;

    sqlx::query(
        "UPDATE users SET encrypted_password=$2,reset_password_token=NULL,\
         reset_password_sent_at=NULL,updated_at=now() WHERE id=$1",
    )
    .bind(recoverable.id)
    .bind(&digest)
    .execute(state.writing())
    .await?;
    crate::models::user::send_password_change_notification(
        &mut state.redis.clone(),
        recoverable.id,
    )
    .await?;

    Ok(Outcome::Reset(recoverable.id))
}

async fn revoke_everything(state: &AppState, user_id: i64) -> AppResult<()> {
    let mut redis = state.redis.clone();
    let user = crate::models::user::PersistedUser::find(state.writing(), user_id).await?;
    crate::models::session_activation::destroy_all(state.writing(), &mut redis, user_id).await?;
    user.revoke_access(state.writing(), &mut redis, chrono::Utc::now().naive_utc())
        .await
}

async fn respond_new(
    state: &AppState,
    web: &mut Web,
    email: Option<&str>,
    email_errors: &[String],
) -> Response {
    match render_new(state, web, email, email_errors).await {
        Ok(rendered) => finish_html(web, rendered),
        Err(error) => web.halt(error),
    }
}

async fn respond_edit(
    state: &AppState,
    web: &mut Web,
    token: Option<&str>,
    errors: &Errors,
    has_encrypted_password: bool,
) -> Response {
    match render_edit(state, web, token, errors, has_encrypted_password).await {
        Ok(rendered) => finish_html(web, rendered),
        Err(error) => web.halt(error),
    }
}

async fn chrome(state: &AppState, web: &Web) -> AppResult<Option<UserChrome>> {
    match web.current.as_ref() {
        Some(current) => Ok(Some(
            UserChrome::load(state.reading(), current.user.id).await?,
        )),
        None => Ok(None),
    }
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    email: Option<&str>,
    email_errors: &[String],
) -> AppResult<page::Rendered> {
    use crate::app::views::auth::passwords::new::{self as view, New};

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

    let body = view::render(&New {
        locale: &locale,
        url: &web.routes.user_password_path(),
        authenticity_token: Some(&token),
        domain: &hosts.local_domain,
        email,
        email_errors,
        error_messages: &messages,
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

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    reset_password_token: Option<&str>,
    errors: &Errors,
    has_encrypted_password: bool,
) -> AppResult<page::Rendered> {
    use crate::app::views::auth::passwords::edit::{self as view, Edit};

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

    let mut base = errors.token.clone();
    base.extend(errors.base.iter().cloned());
    let messages = error_messages::render(&locale, errors.count(), &base);

    let body = view::render(&Edit {
        locale: &locale,
        url: &web.routes.user_password_path(),
        authenticity_token: Some(&token),
        reset_password_token,
        password_errors: &errors.password,
        password_confirmation_errors: &errors.password_confirmation,
        error_messages: &messages,
        seamless_external_login:
            crate::app::controllers::auth::sessions_controller::seamless_external_login(state),
        has_encrypted_password,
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
