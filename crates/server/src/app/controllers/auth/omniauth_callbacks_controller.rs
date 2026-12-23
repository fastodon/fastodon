use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::error::{AppError, AppResult};
use crate::AppState;

pub const CAS_PATH: &str = "/auth/auth/cas";
pub const CAS_CALLBACK_PATH: &str = "/auth/auth/cas/callback";
pub const OIDC_PATH: &str = "/auth/auth/openid_connect";
pub const OIDC_CALLBACK_PATH: &str = "/auth/auth/openid_connect/callback";
pub const OIDC_LOGOUT_PATH: &str = "/auth/auth/openid_connect/logout";
pub const SAML_PATH: &str = "/auth/auth/saml";
pub const SAML_CALLBACK_PATH: &str = "/auth/auth/saml/callback";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(CAS_PATH, post(cas_authorize))
        .route(CAS_CALLBACK_PATH, get(cas_callback).post(cas_callback))
        .route(OIDC_PATH, post(oidc_authorize))
        .route(OIDC_CALLBACK_PATH, get(oidc_callback).post(oidc_callback))
        .route(OIDC_LOGOUT_PATH, get(oidc_logout).post(oidc_logout))
        .route(SAML_PATH, post(saml_authorize))
        .route(SAML_CALLBACK_PATH, get(saml_callback).post(saml_callback))
}

pub async fn saml_authorize(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match crate::vendor::action_controller::Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => {
            return crate::app::controllers::application_controller::halt(&state, error, None);
        }
    };
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let callback = format!("{}auth/auth/saml/callback", web.routes.root_url());
    let issuer = web.routes.root_url();
    let Some(config) =
        crate::vendor::omniauth::SamlConfig::from_env(&state.env, &callback, &issuer)
    else {
        let path = web.routes.new_user_session_path();
        return web.redirect_to(&path);
    };
    match crate::vendor::omniauth::saml_authorization_url(&config, &mut web.rails_session, &params)
    {
        Ok(url) => web.redirect_to(&url),
        Err(error) => web.halt(AppError::Internal(error)),
    }
}

pub async fn saml_callback(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match crate::vendor::action_controller::Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => {
            return crate::app::controllers::application_controller::halt(&state, error, None);
        }
    };
    let peer_address = peer.map(|Extension(ConnectInfo(peer))| peer);
    let mut web = match begin_web(
        &state,
        peer_address,
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let callback = format!("{}auth/auth/saml/callback", web.routes.root_url());
    let issuer = web.routes.root_url();
    let Some(config) =
        crate::vendor::omniauth::SamlConfig::from_env(&state.env, &callback, &issuer)
    else {
        return failure(&mut web, "SAML");
    };
    let Some(response) = params
        .get("SAMLResponse")
        .and_then(serde_json::Value::as_str)
    else {
        return failure(&mut web, "SAML");
    };
    let auth = match crate::vendor::omniauth::saml_auth(&config, response, &mut web.rails_session) {
        Ok(auth) => auth,
        Err(_) => return failure(&mut web, "SAML"),
    };
    match complete(&state, &mut web, &headers, peer_address, auth).await {
        Ok(path) => web.redirect_to(&path),
        Err(AppError::Validation(_)) => creation_failure(&mut web),
        Err(error) => web.halt(error),
    }
}

pub async fn oidc_authorize(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let callback = format!("{}auth/auth/openid_connect/callback", web.routes.root_url());
    let Some(config) = crate::vendor::omniauth::OidcConfig::from_env(&state.env, &callback) else {
        let path = web.routes.new_user_session_path();
        return web.redirect_to(&path);
    };
    match crate::vendor::omniauth::oidc_authorization_url(&config, &mut web.rails_session).await {
        Ok(url) => web.redirect_to(&url),
        Err(error) => web.halt(AppError::Internal(error)),
    }
}

pub async fn oidc_callback(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match crate::vendor::action_controller::Parameters::from_request(request).await {
        Ok(params) => serde_json::Value::Object(params.value),
        Err(error) => {
            return crate::app::controllers::application_controller::halt(&state, error, None);
        }
    };
    let peer_address = peer.map(|Extension(ConnectInfo(peer))| peer);
    let mut web = match begin_web(
        &state,
        peer_address,
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let callback = format!("{}auth/auth/openid_connect/callback", web.routes.root_url());
    let Some(config) = crate::vendor::omniauth::OidcConfig::from_env(&state.env, &callback) else {
        return failure(&mut web, "OpenID Connect");
    };
    let auth =
        match crate::vendor::omniauth::oidc_auth(&config, &params, &mut web.rails_session).await {
            Ok(auth) => auth,
            Err(_) => return failure(&mut web, "OpenID Connect"),
        };
    match complete(&state, &mut web, &headers, peer_address, auth).await {
        Ok(path) => web.redirect_to(&path),
        Err(AppError::Validation(_)) => creation_failure(&mut web),
        Err(error) => web.halt(error),
    }
}

pub async fn oidc_logout(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let callback = format!("{}auth/auth/openid_connect/callback", web.routes.root_url());
    let Some(config) = crate::vendor::omniauth::OidcConfig::from_env(&state.env, &callback) else {
        let path = web.routes.new_user_session_path();
        return web.redirect_to(&path);
    };
    match crate::vendor::omniauth::oidc_logout_url(&config).await {
        Ok(Some(url)) => web.redirect_to(&url),
        Ok(None) => {
            let path = web.routes.new_user_session_path();
            web.redirect_to(&path)
        }
        Err(error) => web.halt(AppError::Internal(error)),
    }
}

pub async fn cas_authorize(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let callback = format!("{}auth/auth/cas/callback", web.routes.root_url());
    let Some(config) = crate::vendor::omniauth::CasConfig::from_env(&state.env, &callback) else {
        let path = web.routes.new_user_session_path();
        return web.redirect_to(&path);
    };
    web.redirect_to(&config.login_url())
}

pub async fn cas_callback(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match crate::vendor::action_controller::Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => {
            return crate::app::controllers::application_controller::halt(&state, error, None);
        }
    };
    let peer_address = peer.map(|Extension(ConnectInfo(peer))| peer);
    let mut web = match begin_web(
        &state,
        peer_address,
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let callback = format!("{}auth/auth/cas/callback", web.routes.root_url());
        let Some(config) = crate::vendor::omniauth::CasConfig::from_env(&state.env, &callback)
        else {
            return Ok(failure(&mut web, "CAS"));
        };
        if params.get("logoutRequest").is_some() {
            return Ok(web.finish((axum::http::StatusCode::OK, "OK").into_response()));
        }
        let Some(ticket) = params.get("ticket").and_then(serde_json::Value::as_str) else {
            return Ok(failure(&mut web, "CAS"));
        };
        let body = fetch_cas_validation(&config, ticket).await?;
        let Some(auth) = crate::vendor::omniauth::cas_auth(&config, &body) else {
            return Ok(failure(&mut web, "CAS"));
        };
        Ok(
            match complete(&state, &mut web, &headers, peer_address, auth).await {
                Ok(path) => web.redirect_to(&path),
                Err(AppError::Validation(_)) => creation_failure(&mut web),
                Err(error) => web.halt(error),
            },
        )
    }
    .await;
    web.respond(result)
}

fn ca_bundles(path: &std::path::Path) -> AppResult<Vec<Vec<u8>>> {
    let files = if path.is_dir() {
        std::fs::read_dir(path)
            .map_err(|error| AppError::Internal(error.to_string()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect::<Vec<_>>()
    } else {
        vec![path.to_owned()]
    };
    files
        .into_iter()
        .map(|file| std::fs::read(file).map_err(|error| AppError::Internal(error.to_string())))
        .collect()
}

async fn fetch_cas_validation(
    config: &crate::vendor::omniauth::CasConfig,
    ticket: &str,
) -> AppResult<String> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .tls_danger_accept_invalid_certs(config.disable_ssl_verification);
    if let Some(path) = config.ca_path.clone() {
        let bundles =
            crate::app::lib::request::detached(move || ca_bundles(std::path::Path::new(&path)))
                .await?;
        for bytes in bundles {
            let certificates = reqwest::Certificate::from_pem_bundle(&bytes)
                .or_else(|_| {
                    reqwest::Certificate::from_der(&bytes).map(|certificate| vec![certificate])
                })
                .map_err(|error| AppError::Internal(error.to_string()))?;
            builder = builder.tls_certs_merge(certificates);
        }
    }
    let client = builder
        .build()
        .map_err(|error| AppError::Internal(error.to_string()))?;
    client
        .get(config.validation_url(ticket))
        .header(axum::http::header::ACCEPT, "*/*")
        .send()
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?
        .text()
        .await
        .map_err(|error| AppError::Internal(error.to_string()))
}

async fn complete(
    state: &AppState,
    web: &mut Web,
    headers: &HeaderMap,
    peer: Option<std::net::SocketAddr>,
    auth: crate::models::user_auth::OmniauthAuth,
) -> AppResult<String> {
    let now = chrono::Utc::now();
    let date = crate::app::services::activitypub_context::http_date(now);
    let runtime = state.runtime.clone();
    let store = runtime.storage_backend()?;
    let avatar = crate::models::user_auth::AvatarImport {
        storage: crate::models::concerns::attachmentable::Storage {
            options: &runtime.renderer.paperclip,
            store: &store,
        },
        fetch: crate::models::concerns::remotable::Fetch {
            date: &date,
            environment: &state.request,
            signer: None,
        },
    };
    let mut redis = state.redis.clone();
    let signed_in_user_id = web.current.as_ref().map(|current| current.user.id);
    let mut user = crate::models::user_auth::find_for_omniauth(
        state.writing(),
        &mut redis,
        &crate::models::user_auth::OmniauthConfig::from_env(&state.env),
        &auth,
        signed_in_user_id,
        avatar,
        now,
    )
    .await?;
    user.update_sign_in(
        state.writing(),
        &mut redis,
        true,
        crate::models::user::active_duration_days(),
    )
    .await?;
    crate::app::controllers::auth::sessions_controller::sign_in(
        &mut web.rails_session,
        user.id,
        &user.encrypted_password,
    );
    let remote_ip = crate::support::action_dispatch::remote_ip::for_headers(
        headers,
        peer.map(|peer| peer.ip()),
        &state.env,
    )?;
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok());
    crate::app::controllers::auth::sessions_controller::activate_web_session(
        state,
        web,
        user.id,
        user_agent,
        Some(&remote_ip),
    )
    .await?;
    crate::models::login_activity::NewLoginActivity {
        authentication_method: Some("omniauth".to_owned()),
        provider: Some(auth.provider.clone()),
        ip: Some(remote_ip),
        user_agent: user_agent.map(str::to_owned),
        success: Some(true),
        user_id: Some(user.id),
        ..Default::default()
    }
    .create(state.writing())
    .await?;
    let locale = web.locale();
    let label = provider_label(state, &locale, &auth.provider);
    web.flash.set(
        crate::support::action_dispatch::flash::NOTICE,
        serde_json::Value::String(crate::app::controllers::controllers_i18n::t_with(
            &locale,
            "devise.omniauth_callbacks.success",
            &[("kind", &label)],
        )),
    );
    if crate::models::user_auth::email_present(Some(&user.email)) == Some(true) {
        Ok(
            crate::app::controllers::auth::sessions_controller::take_stored_location(
                &mut web.rails_session,
            )
            .unwrap_or_else(|| web.routes.root_path()),
        )
    } else {
        Ok(crate::config::routes::with_query(
            &web.routes.auth_setup_path(),
            &[("missing_email", Some("1".to_owned()))],
        ))
    }
}

fn provider_label(state: &AppState, locale: &str, provider: &str) -> String {
    let display = match provider {
        "cas" => crate::config::env::get(&state.env, "CAS_DISPLAY_NAME"),
        "saml" => crate::config::env::get(&state.env, "SAML_DISPLAY_NAME"),
        "openid_connect" => crate::config::env::get(&state.env, "OIDC_DISPLAY_NAME"),
        _ => None,
    };
    let key = format!("auth.providers.{provider}");
    let translated = crate::app::views::views_i18n::t(locale, &key);
    crate::app::helpers::application_helper::provider_sign_in_label(
        display,
        (!translated.is_empty()).then_some(translated),
        provider,
    )
}

fn failure(web: &mut Web, kind: &str) -> Response {
    let locale = web.locale();
    web.flash.set(
        crate::support::action_dispatch::flash::ALERT,
        serde_json::Value::String(crate::app::controllers::controllers_i18n::t_with(
            &locale,
            "devise.omniauth_callbacks.failure",
            &[("kind", kind), ("reason", "invalid credentials")],
        )),
    );
    let path = web.routes.new_user_session_path();
    web.redirect_to(&path)
}

fn creation_failure(web: &mut Web) -> Response {
    let locale = web.locale();
    web.flash.set(
        crate::support::action_dispatch::flash::ALERT,
        serde_json::Value::String(
            crate::app::controllers::controllers_i18n::t(
                &locale,
                "devise.failure.omniauth_user_creation_failure",
            )
            .to_owned(),
        ),
    );
    let path = web.routes.new_user_session_path();
    web.redirect_to(&path)
}
