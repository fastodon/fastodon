use crate::vendor::ruby_string::presence;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, OriginalUri, RawQuery, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::auth::sessions_controller::store_location_for;
use crate::app::controllers::settings::base_controller::{finish_html, finish_page};
use crate::app::views::oauth::authorizations::{self as view, New, Scope as ViewScope};
use crate::app::views::page::{self, ModalPage, Request as PageRequest};
use crate::error::{AppError, AppResult};
use crate::vendor::doorkeeper::application::{Application, COLUMNS};
use crate::AppState;

pub const PATH: &str = "/oauth/authorize";
pub const NATIVE_PATH: &str = "/oauth/authorize/native";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PATH, get(new).post(create).delete(destroy))
        .route(NATIVE_PATH, get(show))
}

#[derive(Debug, Clone)]
pub(crate) struct PreAuthorization {
    application: Application,
    pub(crate) redirect_uri: String,
    response_type: String,
    response_mode: String,
    scope: String,
    pub(crate) state: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct OAuthError {
    name: &'static str,
    pub(crate) description: String,
    pub(crate) status: StatusCode,
    redirect_uri: Option<String>,
    state: Option<String>,
}

/// `store_current_location`, prepended to run first. `require_functional!` waits for
/// `before_action`, as the app sign-up flow skips it.
async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    location: &str,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    let mut web = begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            require_functional: false,
            ..Guards::default()
        },
    )
    .await?;
    store_location_for(&mut web.rails_session, Some(location));
    Ok(web)
}

/// The filters after `store_current_location`: `require_reauth!` (`new` only),
/// `require_functional!` and `authenticate_resource_owner!`.
async fn before_action(
    state: &AppState,
    web: &mut Web,
    params: &HashMap<String, String>,
    new_action: bool,
) -> AppResult<Option<Response>> {
    use crate::app::controllers::auth::registrations_controller::{
        created_by_app_id, REGISTRATION_APP_ID,
    };
    use crate::app::controllers::concerns::reauth_concern::{
        reauth_key, REAUTHED_FOR, REQUIRE_REAUTH_FOR,
    };

    let prompt = params.get("prompt").map(String::as_str);
    if new_action && matches!(prompt, Some("login" | "create")) {
        let key = serde_json::Value::String(reauth_key(
            params
                .get("client_id")
                .map(String::as_str)
                .unwrap_or_default(),
            params.get("state").map(String::as_str).unwrap_or_default(),
        ));
        if web.current.is_some() {
            if web.rails_session.delete(REAUTHED_FOR).as_ref() != Some(&key) {
                web.rails_session.set(REQUIRE_REAUTH_FOR, key);
                return Ok(Some(render_require_reauth(state, web).await));
            }
        } else {
            web.rails_session.set(REQUIRE_REAUTH_FOR, key);
        }
    }

    // `require_functional!`, skipped in the app sign-up flow; `mfa_setup_path` gets `oauth`.
    if let Some(current) = &web.current {
        if created_by_app_id(&web.rails_session).is_none() {
            if let Some(failure) =
                crate::app::controllers::application_controller::require_functional_failure(
                    current,
                    state.writing(),
                    &web.routes,
                )
                .await?
            {
                let path = if failure.missing_2fa {
                    crate::config::routes::with_query(
                        &web.routes.settings_otp_authentication_path(),
                        &[("oauth", Some("true".to_owned()))],
                    )
                } else {
                    failure.redirect
                };
                return Ok(Some(web.redirect_to(&path)));
            }
        }
    }

    // `authenticate_resource_owner!`: an app asking to sign up goes to the registration form,
    // remembering the app.
    if web.current.is_none() {
        if prompt == Some("create") {
            let application_id: Option<i64> =
                sqlx::query_scalar("SELECT id FROM oauth_applications WHERE uid=$1")
                    .bind(params.get("client_id"))
                    .fetch_optional(state.reading())
                    .await?;
            // `Doorkeeper::OAuth::Client.find(...).id` raises `NoMethodError` for an unknown one.
            let application_id = application_id
                .ok_or_else(|| AppError::Internal("undefined method 'id' for nil".to_owned()))?;
            web.rails_session
                .set(REGISTRATION_APP_ID, serde_json::Value::from(application_id));
            let path = crate::config::routes::with_query(
                &web.routes.new_user_registration_path(),
                &[("invite_code", params.get("invite_code").cloned())],
            );
            return Ok(Some(web.redirect_to(&path)));
        }
        let path = web.routes.new_user_session_path();
        return Ok(Some(web.redirect_to(&path)));
    }
    Ok(None)
}

async fn render_require_reauth(state: &AppState, web: &mut Web) -> Response {
    let locale = web.locale();
    let rendered = async {
        let account_id = web
            .current
            .as_ref()
            .map(|current| current.user.account_id)
            .unwrap_or_default();
        let username: String = sqlx::query_scalar("SELECT username FROM accounts WHERE id=$1")
            .bind(account_id)
            .fetch_one(state.reading())
            .await?;
        let handle = format!("{username}@{}", state.hosts().local_domain);
        let sign_out_path = crate::config::routes::with_query(
            &web.routes.destroy_user_session_path(),
            &[("continue_to_stored_location", Some("true".to_owned()))],
        );
        let body = view::render_require_reauth(&locale, &handle, &sign_out_path);
        let title = view::require_reauth_page_title(&locale);
        render_modal(state, web, Some(&title), &body).await
    }
    .await;
    finish_page(web, rendered)
}

/// The signed-in user's `created_by_application_id`.
async fn created_by_application_id(state: &AppState, user_id: i64) -> AppResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT created_by_application_id FROM users WHERE id=$1")
            .bind(user_id)
            .fetch_one(state.reading())
            .await?,
    )
}

async fn authorize_client(
    state: &AppState,
    params: &HashMap<String, String>,
) -> Result<(Application, String), OAuthError> {
    let state_param = presence(params.get("state")).map(str::to_owned);
    let client_id = presence(params.get("client_id")).ok_or_else(|| OAuthError {
        name: "invalid_request",
        description: "The request is missing a required parameter, includes an invalid parameter value, or is otherwise malformed.".to_owned(),
        status: StatusCode::BAD_REQUEST,
        redirect_uri: None,
        state: state_param.clone(),
    })?;
    let application = sqlx::query_as::<_, Application>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM oauth_applications WHERE uid=$1"
    )))
    .bind(client_id)
    .fetch_optional(state.reading())
    .await
    .map_err(|error| internal_error(error.to_string()))?
    .ok_or_else(|| OAuthError {
        name: "invalid_client",
        description: "Client authentication failed due to unknown client, no client authentication included, or unsupported authentication method.".to_owned(),
        status: StatusCode::UNAUTHORIZED,
        redirect_uri: None,
        state: state_param.clone(),
    })?;
    let redirect_uri = presence(params.get("redirect_uri"))
        .map(str::to_owned)
        .ok_or_else(|| invalid_redirect(state_param.clone()))?;
    if !crate::vendor::doorkeeper::redirect_uri_matches(&redirect_uri, &application.redirect_uri) {
        return Err(invalid_redirect(state_param));
    }
    Ok((application, redirect_uri))
}

pub(crate) async fn pre_authorize(
    state: &AppState,
    params: &HashMap<String, String>,
) -> Result<PreAuthorization, OAuthError> {
    let (application, redirect_uri) = authorize_client(state, params).await?;
    let state_param = presence(params.get("state")).map(str::to_owned);
    let response_type = presence(params.get("response_type"))
        .unwrap_or_default()
        .to_owned();
    if response_type != "code" {
        return Err(redirectable_error(
            "unsupported_response_type",
            "The authorization server does not support this response type.",
            &redirect_uri,
            state_param,
        ));
    }
    let response_mode = presence(params.get("response_mode"))
        .unwrap_or("query")
        .to_owned();
    if !matches!(response_mode.as_str(), "query" | "form_post") {
        return Err(redirectable_error(
            "unsupported_response_mode",
            "The authorization server does not support this response mode.",
            &redirect_uri,
            state_param,
        ));
    }
    let scope = match presence(params.get("scope")) {
        Some(scope) => crate::vendor::doorkeeper::scopes_from_string(scope).join(" "),
        None => {
            let allowed = crate::vendor::doorkeeper::scopes_from_string(&application.scopes);
            if allowed.is_empty() {
                crate::vendor::doorkeeper::default_scopes_string()
            } else {
                crate::vendor::doorkeeper::DEFAULT_SCOPES
                    .iter()
                    .filter(|scope| allowed.contains(&scope.to_string()))
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
    };
    let requested = crate::vendor::doorkeeper::scopes_from_string(&scope);
    let mut allowed = crate::vendor::doorkeeper::scopes_from_string(&application.scopes);
    if allowed.is_empty() {
        allowed = crate::vendor::doorkeeper::DEFAULT_SCOPES
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect();
    }
    if requested.is_empty()
        || requested.iter().any(|scope| {
            !allowed.contains(scope) || !crate::vendor::doorkeeper::server_scopes().contains(scope)
        })
    {
        return Err(redirectable_error(
            "invalid_scope",
            "The requested scope is invalid, unknown, or malformed.",
            &redirect_uri,
            state_param,
        ));
    }
    let code_challenge = presence(params.get("code_challenge")).map(str::to_owned);
    let code_challenge_method = presence(params.get("code_challenge_method")).map(str::to_owned);
    if code_challenge.is_some() && code_challenge_method.as_deref() != Some("S256") {
        return Err(redirectable_error(
            "invalid_request",
            "The code challenge method is invalid.",
            &redirect_uri,
            state_param,
        ));
    }
    Ok(PreAuthorization {
        application,
        redirect_uri,
        response_type,
        response_mode,
        scope,
        state: state_param,
        code_challenge,
        code_challenge_method,
    })
}

async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    RawQuery(raw): RawQuery,
) -> Response {
    let location = uri
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or(PATH);
    let mut web = match begin(&state, peer, &headers, location).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        if let Some(response) = before_action(&state, &mut web, &params, true).await? {
            return Ok(response);
        }
        let pre = match pre_authorize(&state, &params).await {
            Ok(pre) => pre,
            Err(error) => return Ok(respond_error(&state, &mut web, error).await),
        };
        let user_id = web
            .current
            .as_ref()
            .map(|current| current.user.id)
            .unwrap_or_default();
        // `skip_authorization?`: a superapp, or an account just created through this app's
        // `prompt=create` request.
        let user_created_through_app = params.get("prompt").map(String::as_str) == Some("create")
            && crate::app::controllers::auth::registrations_controller::created_by_app_id(
                &web.rails_session,
            ) == Some(pre.application.id)
            && created_by_application_id(&state, user_id).await?.is_none();
        let force_login =
            crate::vendor::active_model::truthy(params.get("force_login").map(String::as_str));
        let reusable = if pre.application.confidential && !force_login {
            matching_token(&state, &pre, user_id).await?
        } else {
            false
        };
        if pre.application.superapp || user_created_through_app || reusable {
            return Ok(authorize(&state, &mut web, &pre, user_id).await);
        }
        let rendered = render_new(&state, &mut web, &pre).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    request: Request,
) -> Response {
    let location = uri
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or(PATH);
    let mut web = match begin(&state, peer, &headers, location).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = crate::vendor::action_controller::Parameters::from_request(request)
            .await?
            .strings();
        if let Some(response) = before_action(&state, &mut web, &params, false).await? {
            return Ok(response);
        }
        let pre = match pre_authorize(&state, &params).await {
            Ok(pre) => pre,
            Err(error) => return Ok(respond_error(&state, &mut web, error).await),
        };
        let user_id = web
            .current
            .as_ref()
            .map(|current| current.user.id)
            .unwrap_or_default();
        Ok(authorize(&state, &mut web, &pre, user_id).await)
    }
    .await;
    web.respond(result)
}

async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    request: Request,
) -> Response {
    let location = uri
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or(PATH);
    let mut web = match begin(&state, peer, &headers, location).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = crate::vendor::action_controller::Parameters::from_request(request)
            .await?
            .strings();
        if let Some(response) = before_action(&state, &mut web, &params, false).await? {
            return Ok(response);
        }
        let redirect_uri = match authorize_client(&state, &params).await {
            Ok((_, redirect_uri)) => redirect_uri,
            Err(error) => return Ok(respond_error(&state, &mut web, error).await),
        };
        if presence(params.get("response_type")) != Some("code") {
            let error = OAuthError {
                name: "unsupported_grant_type",
                description:
                    "The authorization grant type is not supported by the authorization server."
                        .to_owned(),
                status: StatusCode::OK,
                redirect_uri: None,
                state: None,
            };
            return Ok(respond_error(&state, &mut web, error).await);
        }
        Ok(deny(
            &state,
            &mut web,
            &redirect_uri,
            presence(params.get("state")).map(str::to_owned),
            presence(params.get("response_mode")) == Some("form_post"),
        )
        .await)
    }
    .await;
    web.respond(result)
}

async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    RawQuery(raw): RawQuery,
) -> Response {
    let location = uri
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or(NATIVE_PATH);
    let mut web = match begin(&state, peer, &headers, location).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let params = match crate::vendor::action_controller::Parameters::query_strings(raw.as_deref()) {
        Ok(params) => params,
        Err(error) => return web.halt(error),
    };
    match before_action(&state, &mut web, &params, false).await {
        Ok(Some(response)) => return response,
        Ok(None) => {}
        Err(error) => return web.halt(error),
    }
    let body = view::render_show(
        &web.locale(),
        params.get("code").map(String::as_str).unwrap_or_default(),
    );
    let rendered = render_modal(&state, &mut web, None, &body).await;
    finish_page(&mut web, rendered)
}

async fn matching_token(state: &AppState, pre: &PreAuthorization, user_id: i64) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM oauth_access_tokens WHERE application_id=$1 AND resource_owner_id=$2 AND scopes=$3 AND revoked_at IS NULL AND (expires_in IS NULL OR created_at + MAKE_INTERVAL(secs => expires_in) > NOW()))",
    )
    .bind(pre.application.id)
    .bind(user_id)
    .bind(&pre.scope)
    .fetch_one(state.reading())
    .await?)
}

async fn authorize(
    state: &AppState,
    web: &mut Web,
    pre: &PreAuthorization,
    user_id: i64,
) -> Response {
    let token = crate::vendor::doorkeeper::unique_token();
    let inserted = sqlx::query(
        "INSERT INTO oauth_access_grants (resource_owner_id,application_id,token,expires_in,redirect_uri,created_at,revoked_at,scopes,code_challenge,code_challenge_method) VALUES ($1,$2,$3,600,$4,(now() AT TIME ZONE 'UTC'),NULL,$5,$6,$7)",
    )
    .bind(user_id)
    .bind(pre.application.id)
    .bind(&token)
    .bind(&pre.redirect_uri)
    .bind(&pre.scope)
    .bind(&pre.code_challenge)
    .bind(&pre.code_challenge_method)
    .execute(state.writing())
    .await;
    if let Err(error) = inserted {
        return web.halt(error.into());
    }
    if let Err(error) = after_successful_authorization(state, web, pre, user_id).await {
        return web.halt(error);
    }
    if crate::vendor::doorkeeper::OOB_REDIRECT_URIS.contains(&pre.redirect_uri.as_str()) {
        let path = redirect_with_params(NATIVE_PATH, &[("code", Some(token))]);
        return web.redirect_to(&path);
    }
    let values = [("code", Some(token)), ("state", pre.state.clone())];
    if pre.response_mode == "form_post" {
        return form_post(state, web, &pre.redirect_uri, &values).await;
    }
    web.redirect_to(&redirect_with_params(&pre.redirect_uri, &values))
}

/// The grant's lifetime, Doorkeeper's default `authorization_code_expires_in`.
const ACCESS_GRANT_EXPIRES_IN: u64 = 600;

/// `after_successful_authorization`: authorizing the app the account was just created through
/// lets the token exchange record it as `created_by_application`.
async fn after_successful_authorization(
    state: &AppState,
    web: &mut Web,
    pre: &PreAuthorization,
    user_id: i64,
) -> AppResult<()> {
    let created_by_app = web
        .rails_session
        .delete(crate::app::controllers::auth::registrations_controller::CREATED_BY_APP_ID);
    if created_by_app.as_ref().and_then(serde_json::Value::as_i64) != Some(pre.application.id)
        || created_by_application_id(state, user_id).await?.is_some()
    {
        return Ok(());
    }
    let mut redis = state.redis.clone();
    redis::cmd("SET")
        .arg(super::tokens_controller::track_created_by_application_id_key(user_id))
        .arg(pre.application.id)
        .arg("EX")
        .arg(ACCESS_GRANT_EXPIRES_IN)
        .exec_async(&mut redis)
        .await?;
    Ok(())
}

/// `pre_auth.error = Doorkeeper::Errors::AccessDenied; pre_auth.error_response.redirect_uri`:
/// the redirect URI with the error, its description in `locale` and the state in its query.
/// Errs as `URI#query=` raises for an opaque (out-of-band) redirect URI.
pub fn access_denied_redirect_uri(
    redirect_uri: &str,
    state: Option<&str>,
    locale: &str,
) -> Result<String, String> {
    crate::vendor::doorkeeper::uri_with_query(
        redirect_uri,
        &[
            ("error", Some("access_denied".to_owned())),
            (
                "error_description",
                Some(
                    crate::app::views::views_i18n::t(
                        locale,
                        "doorkeeper.errors.messages.access_denied",
                    )
                    .to_owned(),
                ),
            ),
            ("state", state.map(str::to_owned)),
        ],
    )
}

async fn deny(
    app: &AppState,
    web: &mut Web,
    redirect_uri: &str,
    state: Option<String>,
    form_post_mode: bool,
) -> Response {
    let values = [
        ("error", Some("access_denied".to_owned())),
        (
            "error_description",
            Some("The resource owner or authorization server denied the request.".to_owned()),
        ),
        ("state", state),
    ];
    if form_post_mode {
        return form_post(app, web, redirect_uri, &values).await;
    }
    web.redirect_to(&redirect_with_params(redirect_uri, &values))
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    pre: &PreAuthorization,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let grouped = crate::app::helpers::application_helper::grouped_scopes(
        &pre.scope.split_whitespace().collect::<Vec<_>>(),
    )
    .map_err(|error| AppError::Internal(error.0))?;
    let titles = grouped
        .iter()
        .map(|scope| {
            (
                crate::app::views::views_i18n::t(
                    &locale,
                    &format!("doorkeeper.grouped_scopes.title.{}", scope.key()),
                )
                .to_owned(),
                crate::app::views::views_i18n::t(
                    &locale,
                    &format!("doorkeeper.grouped_scopes.access.{}", scope.access()),
                )
                .to_owned(),
            )
        })
        .collect::<Vec<_>>();
    let scopes = titles
        .iter()
        .map(|(title, access)| ViewScope { title, access })
        .collect::<Vec<_>>();
    let token = web.csrf_token();
    let body = view::render(&New {
        locale: &locale,
        client_name: &pre.application.name,
        client_id: &pre.application.uid,
        redirect_uri: &pre.redirect_uri,
        code_challenge: pre.code_challenge.as_deref(),
        code_challenge_method: pre.code_challenge_method.as_deref(),
        state: pre.state.as_deref(),
        response_type: &pre.response_type,
        scope: &pre.scope,
        scopes: &scopes,
        assets: &state.web.assets,
        action_path: PATH,
        authenticity_token: Some(&token),
    });
    let title = view::page_title(&locale);
    render_modal(state, web, Some(&title), &body).await
}

async fn render_modal(
    state: &AppState,
    web: &mut Web,
    page_title: Option<&str>,
    body: &str,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let hosts = state.hosts();
    let user = web.current.as_ref().map(|current| current.user.id);
    let chrome = match user {
        Some(id) => Some(crate::app::views::page::UserChrome::load(state.reading(), id).await?),
        None => None,
    };
    let owned = match web.current.as_ref() {
        Some(current) => Some(
            crate::app::controllers::auth::challenges_controller::account_header(
                state,
                current.user.account_id,
                &web.routes,
            )
            .await?,
        ),
        None => None,
    };
    let header = owned.as_ref().map(|value| value.borrow());
    let mascot = page::mascot_url(state).await?;
    let request = PageRequest {
        locale: &locale,
        user: chrome.as_ref(),
        csrf_token: None,
        skip_csrf_meta_tags: false,
        force_color_scheme: None,
        html_classes: None,
        host: &hosts.web_domain,
        web_app: false,
        admin: false,
    };
    Ok(page::render_modal(
        state,
        &request,
        &ModalPage {
            page_title,
            body,
            account_header: header.as_ref(),
            mascot_url: &mascot,
        },
    )
    .await?
    .without_form_action())
}

async fn respond_error(state: &AppState, web: &mut Web, error: OAuthError) -> Response {
    if let Some(uri) = error.redirect_uri.as_deref() {
        let values = [
            ("error", Some(error.name.to_owned())),
            ("error_description", Some(error.description)),
            ("state", error.state),
        ];
        return web.redirect_to(&redirect_with_params(uri, &values));
    }
    let body = view::render_error(&error.description);
    match render_modal(state, web, None, &body).await {
        Ok(rendered) => {
            let mut response = finish_html(web, rendered);
            *response.status_mut() = error.status;
            response
        }
        Err(render_error) => web.halt(render_error),
    }
}

/// `render :form_post` in Mastodon's modal layout: Doorkeeper's page, which posts `values`
/// (those that are set, as `auth.body.compact`) to the client's redirect URI on load.
async fn form_post(
    state: &AppState,
    web: &mut Web,
    redirect_uri: &str,
    values: &[(&str, Option<String>)],
) -> Response {
    let fields: Vec<(&str, &str)> = values
        .iter()
        .filter_map(|(name, value)| value.as_deref().map(|value| (*name, value)))
        .collect();
    let body = view::render_form_post(redirect_uri, &fields);
    match render_modal(state, web, None, &body).await {
        Ok(rendered) => finish_html(web, rendered.allowing_inline_script(view::FORM_POST_SCRIPT)),
        Err(error) => web.halt(error),
    }
}

fn redirect_with_params(uri: &str, values: &[(&str, Option<String>)]) -> String {
    let query = crate::config::routes::to_query(values);
    if query.is_empty() {
        uri.to_owned()
    } else if uri.contains('?') {
        format!("{uri}&{query}")
    } else {
        format!("{uri}?{query}")
    }
}

fn invalid_redirect(state: Option<String>) -> OAuthError {
    OAuthError {
        name: "invalid_redirect_uri",
        description:
            "The requested redirect URI is malformed or doesn't match client redirect URI."
                .to_owned(),
        status: StatusCode::BAD_REQUEST,
        redirect_uri: None,
        state,
    }
}

fn redirectable_error(
    name: &'static str,
    description: &str,
    redirect_uri: &str,
    state: Option<String>,
) -> OAuthError {
    OAuthError {
        name,
        description: description.to_owned(),
        status: StatusCode::BAD_REQUEST,
        redirect_uri: Some(redirect_uri.to_owned()),
        state,
    }
}

fn internal_error(description: String) -> OAuthError {
    OAuthError {
        name: "server_error",
        description,
        status: StatusCode::INTERNAL_SERVER_ERROR,
        redirect_uri: None,
        state: None,
    }
}
