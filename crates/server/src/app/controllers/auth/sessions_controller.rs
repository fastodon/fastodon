use crate::app::controllers::concerns::auth::two_factor_authentication_concern as two_factor;
use crate::app::controllers::settings::base_controller::finish_page;
use crate::config::Routes;
use crate::models::concerns::user::sign_in_token;
use crate::support::action_dispatch::session::Session;
use crate::vendor::ruby_string::is_blank;
use axum::response::IntoResponse;

pub const STORED_LOCATION: &str = "user_return_to";

pub const CHALLENGE_PASSED_AT: &str = "challenge_passed_at";

pub const MAX_2FA_ATTEMPTS_PER_HOUR: i64 = two_factor::MAX_2FA_ATTEMPTS_PER_HOUR;

pub const FAILURE_NOTIFICATION_TTL: i64 = 3600;

pub fn stored_location_for(session: &Session) -> Option<String> {
    session.get_str(STORED_LOCATION).map(str::to_owned)
}

pub fn take_stored_location(session: &mut Session) -> Option<String> {
    session
        .delete(STORED_LOCATION)
        .and_then(|value| value.as_str().map(str::to_owned))
}

pub fn store_location_for(session: &mut Session, url: Option<&str>) {
    match url {
        Some(url) => session.set(STORED_LOCATION, serde_json::Value::String(url.to_owned())),
        None => {
            session.delete(STORED_LOCATION);
        }
    }
}

pub fn home_paths(routes: &Routes, single_user_mode: bool, username: Option<&str>) -> Vec<String> {
    let mut paths = vec![routes.about_path(), routes.explore_path()];
    if single_user_mode {
        if let Some(path) = username.and_then(|username| routes.short_account_path(username)) {
            paths.push(path);
        }
    }
    paths
}

pub fn after_sign_in_path_for(
    routes: &Routes,
    last_url: Option<&str>,
    single_user_mode: bool,
    username: Option<&str>,
) -> String {
    let homes = home_paths(routes, single_user_mode, username);
    match last_url {
        Some(url) if homes.iter().any(|home| home == url) => routes.root_path(),
        Some(url) => url.to_owned(),
        None => routes.root_path(),
    }
}

pub fn sign_in(session: &mut Session, user_id: i64, encrypted_password: &str) {
    crate::vendor::warden::set_user(session, user_id, encrypted_password);
}

pub fn sign_out(session: &mut Session) {
    crate::vendor::warden::logout(session);
    session.delete(CHALLENGE_PASSED_AT);
}

pub async fn activate_web_session(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    user_id: i64,
    user_agent: Option<&str>,
    remote_ip: Option<&str>,
) -> crate::error::AppResult<()> {
    let mut redis = state.redis.clone();
    let session_id = crate::models::session_activation::activate(
        state.writing(),
        &mut redis,
        user_id,
        user_agent,
        remote_ip,
        crate::config::session_activations::max_session_activations(&state.env),
    )
    .await?;
    web.cookie = Some(
        crate::app::controllers::application_controller::signed_session_cookie(
            &session_id,
            &web.secret_key_base,
            chrono::Utc::now() + chrono::Duration::days(365),
            web.secure,
        ),
    );
    Ok(())
}

pub fn second_factor_attempts_key(user_id: i64, now: chrono::DateTime<chrono::Utc>) -> String {
    use chrono::Timelike;
    two_factor::second_factor_attempts_key(user_id, now.hour())
}

pub async fn check_second_factor_rate_limits(
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<bool> {
    let key = second_factor_attempts_key(user_id, now);
    let (attempts,): (i64,) = redis::pipe()
        .atomic()
        .incr(&key, 1)
        .expire(&key, FAILURE_NOTIFICATION_TTL)
        .ignore()
        .query_async(redis)
        .await?;
    Ok(two_factor::rate_limited(attempts))
}

pub async fn clear_2fa_attempt_from_user(
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<()> {
    let key = second_factor_attempts_key(user_id, now);
    redis::cmd("DEL").arg(&key).exec_async(redis).await?;
    Ok(())
}

pub async fn should_notify_failure(
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
) -> crate::error::AppResult<bool> {
    let key = two_factor::failure_notification_key(user_id);
    let previous: Option<String> = redis::cmd("SET")
        .arg(&key)
        .arg("1")
        .arg("EX")
        .arg(FAILURE_NOTIFICATION_TTL)
        .arg("GET")
        .query_async(redis)
        .await?;
    Ok(previous.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_post_sign_in_destination_collapses_the_home_paths() {
        let routes = Routes::new("example.test", true);

        assert_eq!(after_sign_in_path_for(&routes, None, false, None), "/");
        assert_eq!(
            after_sign_in_path_for(&routes, Some("/about"), false, None),
            "/"
        );
        assert_eq!(
            after_sign_in_path_for(&routes, Some("/explore"), false, None),
            "/"
        );
        assert_eq!(
            after_sign_in_path_for(&routes, Some("/settings/profile"), false, None),
            "/settings/profile"
        );
        assert_eq!(
            after_sign_in_path_for(&routes, Some("/@alice"), true, Some("alice")),
            "/"
        );
        assert_eq!(
            after_sign_in_path_for(&routes, Some("/@alice"), false, Some("alice")),
            "/@alice"
        );
    }

    #[test]
    fn the_restarted_session_alert_resolves() {
        assert_eq!(
            crate::app::views::views_i18n::t("en", SESSION_TIMEOUT_KEY),
            "Your session expired. Please login again to continue."
        );
    }

    #[test]
    fn signing_out_drops_the_warden_key_and_the_challenge_grace() {
        let mut session = Session::default();
        session.set(
            CHALLENGE_PASSED_AT,
            serde_json::Value::String("2026-08-05T12:00:00.000Z".to_owned()),
        );
        sign_in(&mut session, 7, "$2a$10$abcdefghijklmnopqrstuvwxyz012");
        assert!(crate::vendor::warden::user(&session).is_some());

        sign_out(&mut session);
        assert_eq!(crate::vendor::warden::user(&session), None);
        assert_eq!(session.get(CHALLENGE_PASSED_AT), None);
        let mut env = crate::support::action_dispatch::request::RequestEnv::default();
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "application/jrd+json".to_owned());
        assert!(wants_json_response(&env));
    }

    #[test]
    fn the_stored_location_round_trips_and_clears() {
        let mut session = Session::default();
        assert_eq!(stored_location_for(&session), None);

        store_location_for(&mut session, Some("/settings/profile"));
        assert_eq!(
            stored_location_for(&session).as_deref(),
            Some("/settings/profile")
        );
        assert_eq!(
            take_stored_location(&mut session).as_deref(),
            Some("/settings/profile")
        );
        assert_eq!(stored_location_for(&session), None);

        store_location_for(&mut session, None);
        assert_eq!(stored_location_for(&session), None);
    }

    #[test]
    fn local_password_lookup_rejects_external_accounts() {
        assert!(!local_password_candidate(""));
        assert!(!local_password_candidate("  \n"));
        assert!(local_password_candidate("$2b$12$hash"));
    }
}

pub const USER_COLUMNS: &str = "id,account_id,role_id,email,encrypted_password,confirmed_at,\
     current_sign_in_at,last_sign_in_at,sign_in_count,approved,disabled";

pub async fn find_for_authentication(
    pool: &sqlx::PgPool,
    email: &str,
) -> crate::error::AppResult<Option<crate::models::user::PersistedUser>> {
    let user = sqlx::query_as::<_, crate::models::user::PersistedUser>(sqlx::AssertSqlSafe(
        format!("SELECT {USER_COLUMNS} FROM users WHERE lower(email) = lower($1) LIMIT 1"),
    ))
    .bind(email)
    .fetch_optional(pool)
    .await?;
    Ok(user.filter(|user| local_password_candidate(&user.encrypted_password)))
}

fn local_password_candidate(encrypted_password: &str) -> bool {
    !encrypted_password.trim().is_empty()
}

pub struct Credentials<'a> {
    pub email: Option<&'a str>,
    pub password: Option<&'a str>,
    pub otp_attempt: Option<&'a str>,
    pub sign_in_token_attempt: Option<&'a str>,
    pub credential: Option<&'a serde_json::Value>,
}

pub fn user_params(params: &crate::vendor::action_controller::Parameters) -> Credentials<'_> {
    let field = |name: &'static str| {
        params
            .dig(&["user", name])
            .and_then(serde_json::Value::as_str)
    };
    Credentials {
        email: field("email"),
        password: field("password"),
        otp_attempt: field("otp_attempt"),
        sign_in_token_attempt: field("sign_in_token_attempt"),
        credential: params.dig(&["user", "credential"]),
    }
}

pub async fn find_user_from_params(
    state: &crate::AppState,
    credentials: &Credentials<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<Option<(crate::models::user::PersistedUser, bool)>> {
    let Some(email) = credentials.email else {
        return Ok(None);
    };
    let password = credentials.password.unwrap_or_default();
    let mut redis = state.redis.clone();

    if let Some(config) = crate::models::user_auth::LdapConfig::from_env(&state.env) {
        if let Some(user) = crate::models::user_auth::authenticate_with_ldap(
            state.writing(),
            &mut redis,
            &config,
            email,
            password,
            now,
        )
        .await?
        {
            return Ok(Some((user, true)));
        }
    }

    // Deviation: PAM sign-in (`PAM_ENABLED`, `Devise::Strategies::TwoFactorPamAuthenticatable`)
    // is not ported, so its strategy never runs here.
    Ok(find_for_authentication(state.reading(), email)
        .await?
        .map(|user| (user, false)))
}

pub async fn find_user(
    state: &crate::AppState,
    session: &Session,
    credentials: &Credentials<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<Option<(crate::models::user::PersistedUser, bool)>> {
    if credentials.email.is_some_and(|email| !is_blank(email)) {
        return find_user_from_params(state, credentials, now).await;
    }
    let Some(id) = two_factor::attempt_user_id(session) else {
        return Ok(None);
    };
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {USER_COLUMNS} FROM users WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(state.reading())
    .await?
    .map(|user| (user, false)))
}

pub struct RequestDetails<'a> {
    pub remote_ip: &'a str,
    pub user_agent: Option<&'a str>,
}

pub async fn on_authentication_success(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    user: &mut crate::models::user::PersistedUser,
    security_measure: &str,
    details: &RequestDetails<'_>,
    login_is_suspicious: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<()> {
    let mut redis = state.redis.clone();

    crate::app::controllers::concerns::reauth_concern::fulfil_reauth_request(
        &mut web.rails_session,
    );
    clear_2fa_attempt_from_user(&mut redis, user.id, now).await?;
    two_factor::clear_attempt_from_session(&mut web.rails_session);

    user.update_sign_in(
        state.writing(),
        &mut redis,
        true,
        crate::models::user::active_duration_days(),
    )
    .await?;

    sign_in(&mut web.rails_session, user.id, &user.encrypted_password);
    activate_web_session(
        state,
        web,
        user.id,
        details.user_agent,
        Some(details.remote_ip),
    )
    .await?;

    crate::models::login_activity::NewLoginActivity {
        authentication_method: Some(security_measure.to_owned()),
        ip: Some(details.remote_ip.to_owned()),
        user_agent: details.user_agent.map(str::to_owned),
        success: Some(true),
        user_id: Some(user.id),
        ..Default::default()
    }
    .create(state.writing())
    .await?;

    if login_is_suspicious {
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            user.id,
            crate::app::workers::user_mail_delivery::Action::SuspiciousSignIn {
                remote_ip: details.remote_ip.to_owned(),
                user_agent: details.user_agent.map(str::to_owned),
                timestamp: now,
            },
            &crate::models::user::mailer_locale(),
            None,
        )
        .await?;
    }

    Ok(())
}

pub async fn on_authentication_failure(
    state: &crate::AppState,
    user_id: i64,
    security_measure: &str,
    failure_reason: &str,
    details: &RequestDetails<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<()> {
    let mut redis = state.redis.clone();

    crate::models::login_activity::NewLoginActivity {
        authentication_method: Some(security_measure.to_owned()),
        failure_reason: Some(failure_reason.to_owned()),
        ip: Some(details.remote_ip.to_owned()),
        user_agent: details.user_agent.map(str::to_owned),
        success: Some(false),
        user_id: Some(user_id),
        ..Default::default()
    }
    .create(state.writing())
    .await?;

    // A failed sign-in token went through a mail already.
    if security_measure == SIGN_IN_TOKEN {
        return Ok(());
    }
    if !should_notify_failure(&mut redis, user_id).await? {
        return Ok(());
    }

    crate::app::workers::user_mail_delivery::enqueue(
        &mut redis,
        user_id,
        crate::app::workers::user_mail_delivery::Action::Failed2fa {
            remote_ip: details.remote_ip.to_owned(),
            user_agent: details.user_agent.map(str::to_owned),
            timestamp: now,
        },
        &crate::models::user::mailer_locale(),
        None,
    )
    .await?;

    Ok(())
}

pub fn routes() -> axum::Router<crate::AppState> {
    use axum::routing::{delete, get};

    axum::Router::new()
        .route("/auth/sign_in", get(new).post(create))
        .route("/auth/sign_out", delete(destroy))
}

async fn chrome_request<'a>(
    state: &crate::AppState,
    web: &'a crate::app::controllers::application_controller::Web,
    locale: &'a str,
    token: &'a str,
    user: Option<&'a crate::app::views::page::UserChrome>,
    host: &'a str,
) -> crate::app::views::page::Request<'a> {
    let _ = (state, web);
    crate::app::views::page::Request {
        locale,
        user,
        csrf_token: Some(token),
        skip_csrf_meta_tags: false,
        force_color_scheme: None,
        html_classes: None,
        host,
        web_app: false,
        admin: false,
    }
}

pub async fn new(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers: axum::http::HeaderMap,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
) -> axum::response::Response {
    use crate::app::controllers::application_controller::{begin_web, Guards};

    let mut web = match begin_web(
        &state,
        peer.map(|axum::Extension(axum::extract::ConnectInfo(peer))| peer),
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };

    if web.current.is_some() {
        let path = web.routes.root_path();
        return web.redirect_to(&path);
    }

    let fullpath = fullpath_of(&uri);
    let rendered = render_new(&state, &mut web, &fullpath, "").await;
    finish_page(&mut web, rendered)
}

fn fullpath_of(uri: &axum::http::Uri) -> String {
    uri.path_and_query()
        .map(|value| value.as_str().to_owned())
        .unwrap_or_else(|| uri.path().to_owned())
}

async fn render_new(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    fullpath: &str,
    email: &str,
) -> crate::error::AppResult<crate::app::views::page::Rendered> {
    use crate::app::views::auth::sessions::new::{self as sign_in_view, New};
    use crate::app::views::auth::shared::links::{self, Links};
    use crate::app::views::page::{self, AuthPage};

    let locale = web.locale();
    let token = web.csrf_token();
    let hosts = state.hosts();

    let registrations = crate::app::helpers::registrations::available_sign_up_url(
        &super::shared::registrations_mode(state).await?,
        crate::config::env::is_true(&state.env, "OMNIAUTH_ONLY"),
    );
    let sign_up_url = match registrations {
        crate::app::helpers::registrations::AvailableSignUpUrl::ExternalJoinMastodon => {
            "https://joinmastodon.org/".to_owned()
        }
        crate::app::helpers::registrations::AvailableSignUpUrl::Internal => {
            web.routes.new_user_registration_url()
        }
    };

    let footer = links::render(&Links {
        locale: &locale,
        user_signed_in: false,
        confirmed: true,
        unconfirmed_email: false,
        controller_name: "sessions",
        login_link: "",
        edit_user_registration_path: &web.routes.edit_user_registration_path(),
        available_sign_up_url: &sign_up_url,
        new_user_password_path: &web.routes.new_user_password_path(),
        new_user_confirmation_path: &web.routes.new_user_confirmation_path(),
        destroy_user_session_path: &web.routes.destroy_user_session_path(),
    });

    let providers = crate::app::lib::content_security_policy::omniauth_providers(&state.env);
    let provider_links: Vec<String> = providers
        .iter()
        .map(|provider| {
            let name = provider.name();
            let display_name = match name {
                "cas" => crate::config::env::get(&state.env, "CAS_DISPLAY_NAME"),
                "saml" => crate::config::env::get(&state.env, "SAML_DISPLAY_NAME"),
                "openid_connect" => crate::config::env::get(&state.env, "OIDC_DISPLAY_NAME"),
                _ => None,
            };
            let key = format!("auth.providers.{name}");
            let translated = crate::app::views::views_i18n::t(&locale, &key);
            let label = crate::app::helpers::application_helper::provider_sign_in_label(
                display_name,
                (!translated.is_empty()).then_some(translated),
                name,
            );
            crate::app::helpers::application_helper::provider_sign_in_link(
                &label,
                &crate::app::controllers::auth::shared::omniauth_authorize_path(name),
                name,
            )
        })
        .collect();
    let body = sign_in_view::render(&New {
        locale: &locale,
        url: &web.routes.new_user_session_path(),
        authenticity_token: Some(&token),
        domain: &hosts.local_domain,
        email,
        omniauth_only: crate::config::env::is_true(&state.env, "OMNIAUTH_ONLY"),
        omniauthable: !providers.is_empty(),
        provider_links: &provider_links,
        seamless_external_login: seamless_external_login(state),
        within_authorization_flow: web.within_authorization_flow(),
        links: &footer,
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = sign_in_view::page_title(&locale);
    let request = chrome_request(state, web, &locale, &token, None, &hosts.web_domain).await;
    let url = format!("{}{fullpath}", web.routes.base());

    page::render_auth(
        state,
        &request,
        &AuthPage {
            page_title: Some(&page_title),
            body: &body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: Some(&page::OpenGraph {
                url: &url,
                description: None,
            }),
        },
    )
    .await
    // `content_security_policy only: :new`, which the failure app's recall runs too.
    .map(page::Rendered::without_form_action)
}

/// `seamless_external_login?`: LDAP, or PAM upstream, which is not ported.
pub fn seamless_external_login(state: &crate::AppState) -> bool {
    crate::models::user_auth::LdapConfig::from_env(&state.env).is_some()
}

pub async fn destroy(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers: axum::http::HeaderMap,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> axum::response::Response {
    use crate::app::controllers::application_controller::{begin_web, Guards};

    let mut web = match begin_web(
        &state,
        peer.map(|axum::Extension(axum::extract::ConnectInfo(peer))| peer),
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params =
            crate::vendor::action_controller::Parameters::query_strings(Some(&env.query_string))?;
        let truthy_param =
            |key: &str| crate::vendor::active_model::truthy(params.get(key).map(String::as_str));
        let continue_to_stored_location = truthy_param("continue_to_stored_location");
        // `continue_after?`: sign-out keeps the stored location, e.g. for the OAuth re-login.
        let continue_after = truthy_param("continue") || continue_to_stored_location;

        let preserved = continue_after
            .then(|| stored_location_for(&web.rails_session))
            .flatten();

        let active_session_id = web
            .current
            .as_ref()
            .map(|current| current.session.session_id.clone());
        sign_out(&mut web.rails_session);
        if let Some(session_id) = active_session_id {
            let mut redis = state.redis.clone();
            crate::models::session_activation::deactivate(
                state.writing(),
                &mut redis,
                Some(&session_id),
            )
            .await?;
        }
        web.cookie = Some(
            crate::app::controllers::application_controller::deleted_session_cookie(web.secure),
        );
        web.flash
            .delete(crate::support::action_dispatch::flash::NOTICE);

        if let Some(location) = preserved {
            store_location_for(&mut web.rails_session, Some(&location));
        }

        let json = wants_json_response(&env);
        let path = after_sign_out_path_for(
            &state,
            &web.routes,
            &mut web.rails_session,
            continue_to_stored_location,
            !json,
        );
        if json {
            use axum::response::IntoResponse;
            return Ok(
                web.finish(axum::Json(serde_json::json!({ "redirect_to": path })).into_response())
            );
        }
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

pub fn wants_json_response(env: &crate::support::action_dispatch::request::RequestEnv) -> bool {
    crate::support::action_dispatch::mime::formats(&env.mime_negotiation())
        .first()
        .and_then(|format| format.symbol.as_deref())
        == Some("json")
}

/// `ApplicationController#after_sign_out_path_for`. With `continue_to_stored_location`, the
/// stored location, which a navigational (HTML) request consumes.
pub fn after_sign_out_path_for(
    state: &crate::AppState,
    routes: &Routes,
    session: &mut Session,
    continue_to_stored_location: bool,
    navigational: bool,
) -> String {
    let omniauth_only = crate::config::env::is_true(&state.env, "OMNIAUTH_ONLY");
    let oidc_enabled = crate::config::env::is_true(&state.env, "OIDC_ENABLED");
    if omniauth_only && oidc_enabled {
        return "/auth/auth/openid_connect/logout".to_owned();
    }
    let stored = continue_to_stored_location
        .then(|| {
            if navigational {
                take_stored_location(session)
            } else {
                stored_location_for(session)
            }
        })
        .flatten();
    stored.unwrap_or_else(|| routes.new_user_session_path())
}

pub const PASSWORD: &str = "password";
pub const OTP: &str = "otp";
pub const WEBAUTHN: &str = "webauthn";

pub const INVALID_OTP_TOKEN: &str = "invalid_otp_token";
pub const SIGN_IN_TOKEN: &str = "sign_in_token";
pub const INVALID_SIGN_IN_TOKEN: &str = "invalid_sign_in_token";
pub const SIGN_IN_TOKEN_RESEND_PARAM: &str =
    crate::app::views::auth::sessions::sign_in_token::RESEND_PARAM;

pub async fn valid_otp_attempt(
    state: &crate::AppState,
    user: &crate::models::user::PersistedUser,
    code: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<bool> {
    if let Some(encryption) = crate::vendor::active_record_encryption::Config::from_env(&state.env)
    {
        if user
            .verify_and_consume_otp(state.writing(), &encryption, code, now.timestamp())
            .await
            .map_err(|error| match error {
                crate::models::user::OtpPersistenceError::Database(error) => error.into(),
                crate::models::user::OtpPersistenceError::Encryption(error) => {
                    crate::error::AppError::Internal(error.to_string())
                }
            })?
        {
            return Ok(true);
        }
    }
    user.invalidate_otp_backup_code(state.writing(), None, code)
        .await
}

pub async fn create(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers: axum::http::HeaderMap,
    request: axum::extract::Request,
) -> axum::response::Response {
    let peer_ip = peer
        .as_ref()
        .map(|axum::Extension(axum::extract::ConnectInfo(peer))| peer.ip());
    use crate::app::controllers::application_controller::{begin_web, halt, Guards};
    use crate::vendor::action_controller::Parameters;

    let fullpath = fullpath_of(request.uri());
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };

    let mut web = match begin_web(
        &state,
        peer.map(|axum::Extension(axum::extract::ConnectInfo(peer))| peer),
        &headers,
        Guards::DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let now = chrono::Utc::now();
        let remote_ip =
            crate::support::action_dispatch::remote_ip::for_headers(&headers, peer_ip, &state.env)
                .unwrap_or_default();
        let user_agent = headers
            .get(axum::http::header::USER_AGENT)
            .and_then(|value| value.to_str().ok());
        let details = RequestDetails {
            remote_ip: &remote_ip,
            user_agent,
        };

        // The before-action chain: `authenticate_with_sign_in_token` (prepended last, so first),
        // `authenticate_with_two_factor`, `check_suspicious!`, then Devise's `create`. Each filter
        // either halts with a response, signs the user in and lets the chain go on, or does
        // nothing. Their conditions look the user up without verifying the password.
        let credentials = user_params(&params);
        let found = find_user(&state, &web.rails_session, &credentials, now).await?;
        let mut signed_in: Option<(crate::models::user::PersistedUser, &str)> = None;

        if let Some((user, _)) = &found {
            if sign_in_token_required(&state, user, now).await? {
                match authenticate_with_sign_in_token(
                    &state,
                    &mut web,
                    &params,
                    &credentials,
                    &details,
                    now,
                )
                .await?
                {
                    Filter::Halt(response) => return Ok(response),
                    Filter::SignedIn(user) => signed_in = Some((user, SIGN_IN_TOKEN)),
                    Filter::Continue => {}
                }
            }
        }

        // A sign-in above cleared the attempt from the session, and the form posts no e-mail:
        // the later filters then find no user.
        let found = if signed_in.is_some() { None } else { found };

        if let Some((user, password_verified_externally)) = &found {
            let (otp_required, has_webauthn) = two_factor_flags(&state, user.id).await?;
            if otp_required || has_webauthn {
                match authenticate_with_two_factor(
                    &state,
                    &mut web,
                    &credentials,
                    user,
                    *password_verified_externally,
                    has_webauthn,
                    &details,
                    now,
                )
                .await?
                {
                    Filter::Halt(response) => return Ok(response),
                    Filter::SignedIn(user) => signed_in = Some((user, OTP)),
                    Filter::Continue => {}
                }
            }
        }

        // `check_suspicious!`.
        let login_is_suspicious = match (&signed_in, &found) {
            (None, Some((user, _))) => {
                crate::app::lib::suspicious_sign_in_detector::suspicious_for_user(
                    state.reading(),
                    user.id,
                    &remote_ip,
                )
                .await?
            }
            _ => false,
        };

        // Devise's `create`: `warden.authenticate!` returns a user a filter signed in, or runs the
        // password strategy.
        let user = match signed_in {
            Some((user, _)) => {
                // Only `on_authentication_success` drops this notice, and it already ran.
                web.flash.set(
                    crate::support::action_dispatch::flash::NOTICE,
                    serde_json::Value::String(
                        crate::app::views::views_i18n::t(&web.locale(), SIGNED_IN_KEY).to_owned(),
                    ),
                );
                user
            }
            None => {
                let authenticated = match found {
                    Some((user, true)) => Some(user),
                    Some((user, false))
                        if credentials.email.is_some_and(|email| !is_blank(email))
                            && crate::vendor::devise::compare_detached(
                                &user.encrypted_password,
                                credentials.password.unwrap_or_default(),
                                None,
                            )
                            .await =>
                    {
                        Some(user)
                    }
                    _ => None,
                };
                let Some(mut user) = authenticated else {
                    return Ok(recall_new(&state, &mut web, &params, &fullpath).await);
                };
                on_authentication_success(
                    &state,
                    &mut web,
                    &mut user,
                    PASSWORD,
                    &details,
                    login_is_suspicious,
                    now,
                )
                .await?;
                user
            }
        };
        let last = take_stored_location(&mut web.rails_session);
        let path = sign_in_destination(&state, &web.routes, &user, last.as_deref()).await?;
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

async fn updated_at_string(
    state: &crate::AppState,
    user_id: i64,
) -> crate::error::AppResult<String> {
    let updated_at: chrono::NaiveDateTime =
        sqlx::query_scalar("SELECT updated_at FROM users WHERE id=$1")
            .bind(user_id)
            .fetch_one(state.reading())
            .await?;
    Ok(updated_at
        .and_utc()
        .format("%Y-%m-%d %H:%M:%S UTC")
        .to_string())
}

/// What a `create` before-action did.
enum Filter {
    /// It rendered or redirected.
    Halt(axum::response::Response),
    /// It signed the user in and let the chain go on to Devise's `create`.
    SignedIn(crate::models::user::PersistedUser),
    Continue,
}

async fn two_factor_flags(
    state: &crate::AppState,
    user_id: i64,
) -> crate::error::AppResult<(bool, bool)> {
    Ok(sqlx::query_as(
        "SELECT otp_required_for_login, EXISTS(SELECT 1 FROM webauthn_credentials w \
         WHERE w.user_id = u.id) FROM users u WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_one(state.reading())
    .await?)
}

async fn find_attempt_user(
    state: &crate::AppState,
    user_id: i64,
) -> crate::error::AppResult<Option<crate::models::user::PersistedUser>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {USER_COLUMNS} FROM users WHERE id = $1"
    )))
    .bind(user_id)
    .fetch_optional(state.reading())
    .await?)
}

/// `restart_session`: the user changed since the attempt was recorded.
fn restart_session(
    web: &mut crate::app::controllers::application_controller::Web,
) -> axum::response::Response {
    two_factor::clear_attempt_from_session(&mut web.rails_session);
    web.flash.set(
        crate::support::action_dispatch::flash::ALERT,
        serde_json::Value::String(
            crate::app::views::views_i18n::t(&web.locale(), SESSION_TIMEOUT_KEY).to_owned(),
        ),
    );
    let path = web.routes.new_user_session_path();
    web.redirect_to(&path)
}

/// `after_sign_in_path_for` with the stored location `last`.
async fn sign_in_destination(
    state: &crate::AppState,
    routes: &Routes,
    user: &crate::models::user::PersistedUser,
    last: Option<&str>,
) -> crate::error::AppResult<String> {
    let single_user_mode = crate::config::single_user_mode::single_user_mode(&state.env);
    let username = if single_user_mode {
        sqlx::query_scalar::<_, String>("SELECT username FROM accounts WHERE id = $1")
            .bind(user.account_id)
            .fetch_optional(state.reading())
            .await?
    } else {
        None
    };
    Ok(after_sign_in_path_for(
        routes,
        last,
        single_user_mode,
        username.as_deref(),
    ))
}

/// Devise's failure app: `warden.authenticate!` failed, so it recalls `new` with the alert, as
/// `unprocessable_content`.
async fn recall_new(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    params: &crate::vendor::action_controller::Parameters,
    fullpath: &str,
) -> axum::response::Response {
    let locale = web.locale();
    web.flash.set_now(
        crate::support::action_dispatch::flash::ALERT,
        serde_json::Value::String(devise_failure_invalid(&locale)),
    );
    // `new` builds the resource from `sign_in_params`.
    let email = user_params(params).email.unwrap_or_default().to_owned();
    let rendered = render_new(state, web, fullpath, &email).await;
    let succeeded = rendered.is_ok();
    let mut response = finish_page(web, rendered);
    if succeeded {
        *response.status_mut() = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
    }
    response
}

/// `i18n_message(:invalid)`: the message names the authentication keys, `downcase_first`.
fn devise_failure_invalid(locale: &str) -> String {
    let human = crate::vendor::active_model_i18n::human_attribute_name(locale, "user", "email");
    let mut chars = human.chars();
    let keys = chars
        .next()
        .map(|first| first.to_lowercase().chain(chars).collect::<String>())
        .unwrap_or_default();
    let message = crate::vendor::i18n::interpolate(
        crate::app::views::views_i18n::t(locale, DEVISE_FAILURE_INVALID_KEY),
        &[("authentication_keys", &keys)],
    );
    match message.strip_prefix(keys.as_str()) {
        Some(rest) if !keys.is_empty() => format!("{}{rest}", human),
        _ => message,
    }
}

/// `sign_in_token_required?`.
async fn sign_in_token_required(
    state: &crate::AppState,
    user: &crate::models::user::PersistedUser,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<bool> {
    let mut redis = state.redis.clone();
    let token_disabled = sign_in_token::disabled(&mut redis, user.id).await?;
    let (otp_required, has_webauthn) = two_factor_flags(state, user.id).await?;
    Ok(sign_in_token::suspicious_inactive_sign_in(
        token_disabled,
        otp_required || has_webauthn,
        &user.encrypted_password,
        user.current_sign_in_at,
        now,
    ))
}

/// `Auth::SignInTokenAuthenticationConcern#authenticate_with_sign_in_token`.
async fn authenticate_with_sign_in_token(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    params: &crate::vendor::action_controller::Parameters,
    credentials: &Credentials<'_>,
    details: &RequestDetails<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<Filter> {
    // `ensure_first_authentication_step(allow_external: false)`: a local password login is
    // prompted for the code; otherwise the attempt recorded in the session goes on.
    let user = if let Some(email) = credentials.email.filter(|email| !is_blank(email)) {
        let Some(user) = find_for_authentication(state.reading(), email).await? else {
            return Ok(Filter::Continue);
        };
        if !crate::vendor::devise::compare_detached(
            &user.encrypted_password,
            credentials.password.unwrap_or_default(),
            None,
        )
        .await
        {
            return Ok(Filter::Continue);
        }
        let response = prompt_for_sign_in_token(state, web, &user, false, details, now).await?;
        return Ok(Filter::Halt(response));
    } else {
        let Some(id) = two_factor::attempt_user_id(&web.rails_session) else {
            return Ok(Filter::Continue);
        };
        let Some(user) = find_attempt_user(state, id).await? else {
            return Ok(Filter::Continue);
        };
        let updated_at = updated_at_string(state, user.id).await?;
        if two_factor::attempt_user_updated_at(&web.rails_session) != Some(updated_at.as_str()) {
            return Ok(Filter::Halt(restart_session(web)));
        }
        user
    };

    if params.dig(&[SIGN_IN_TOKEN_RESEND_PARAM]).is_some() {
        let response = prompt_for_sign_in_token(state, web, &user, true, details, now).await?;
        return Ok(Filter::Halt(response));
    }
    let Some(attempt) = credentials
        .sign_in_token_attempt
        .filter(|attempt| !is_blank(attempt))
    else {
        return Ok(Filter::Continue);
    };

    let mut redis = state.redis.clone();
    if check_second_factor_rate_limits(&mut redis, user.id, now).await? {
        web.flash.set_now(
            crate::support::action_dispatch::flash::ALERT,
            serde_json::Value::String(
                crate::app::views::views_i18n::t(&web.locale(), RATE_LIMITED_KEY).to_owned(),
            ),
        );
        let response = prompt_for_sign_in_token(state, web, &user, false, details, now).await?;
        return Ok(Filter::Halt(response));
    }

    let (token, sent_at) = sign_in_token::find(state.reading(), user.id).await?;
    if sign_in_token::valid(token.as_deref(), sent_at, attempt, now) {
        sign_in_token::clear(state.writing(), user.id).await?;
        let mut user = user;
        on_authentication_success(state, web, &mut user, SIGN_IN_TOKEN, details, false, now)
            .await?;
        return Ok(Filter::SignedIn(user));
    }

    on_authentication_failure(
        state,
        user.id,
        SIGN_IN_TOKEN,
        INVALID_SIGN_IN_TOKEN,
        details,
        now,
    )
    .await?;
    web.flash.set_now(
        crate::support::action_dispatch::flash::ALERT,
        serde_json::Value::String(
            crate::app::views::views_i18n::t(&web.locale(), INVALID_SIGN_IN_TOKEN_KEY).to_owned(),
        ),
    );
    let response = prompt_for_sign_in_token(state, web, &user, false, details, now).await?;
    Ok(Filter::Halt(response))
}

/// `prompt_for_sign_in_token`: mails a new code when asked to or when the current one expired,
/// records the attempt, and renders the code form.
async fn prompt_for_sign_in_token(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    user: &crate::models::user::PersistedUser,
    resend: bool,
    details: &RequestDetails<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<axum::response::Response> {
    use chrono::Timelike;

    let (_, sent_at) = sign_in_token::find(state.reading(), user.id).await?;
    if resend || sign_in_token::expired(sent_at, now) {
        sign_in_token::generate(state.writing(), user.id, now).await?;
        let mut redis = state.redis.clone();
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            user.id,
            crate::app::workers::user_mail_delivery::Action::SignInToken {
                remote_ip: details.remote_ip.to_owned(),
                user_agent: details.user_agent.map(str::to_owned),
                // The job gets `Time.now.utc.to_s`, whole seconds.
                timestamp: now.with_nanosecond(0).unwrap_or(now),
            },
            &crate::models::user::mailer_locale(),
            None,
        )
        .await?;
    }

    let updated_at = updated_at_string(state, user.id).await?;
    two_factor::register_attempt_in_session(&mut web.rails_session, user.id, &updated_at);
    let rendered = render_sign_in_token(state, web, user.id).await;
    Ok(finish_page(web, rendered))
}

async fn render_sign_in_token(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    user_id: i64,
) -> crate::error::AppResult<crate::app::views::page::Rendered> {
    use crate::app::views::auth::sessions::sign_in_token::{self as view, SignInToken};
    use crate::app::views::page::{self, AuthPage};

    let locale = web.locale();
    let token = web.csrf_token();
    let hosts = state.hosts();
    let contact_email = super::shared::contact_email(state).await?;

    let body = view::render(&SignInToken {
        locale: &locale,
        url: &web.routes.new_user_session_path(),
        authenticity_token: Some(&token),
        user_id,
        site_contact_email: (!contact_email.is_empty()).then_some(contact_email.as_str()),
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = view::page_title(&locale);
    let request = chrome_request(state, web, &locale, &token, None, &hosts.web_domain).await;

    page::render_auth(
        state,
        &request,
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

/// `Auth::TwoFactorAuthenticationConcern#authenticate_with_two_factor`.
#[allow(clippy::too_many_arguments)]
async fn authenticate_with_two_factor(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    credentials: &Credentials<'_>,
    user: &crate::models::user::PersistedUser,
    password_verified_externally: bool,
    has_webauthn: bool,
    details: &RequestDetails<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<Filter> {
    let email_present = credentials.email.is_some_and(|email| !is_blank(email));
    // `ensure_first_authentication_step(allow_external: true)` verifies the password itself.
    let password_valid = email_present
        && (password_verified_externally
            || crate::vendor::devise::compare_detached(
                &user.encrypted_password,
                credentials.password.unwrap_or_default(),
                None,
            )
            .await);
    let user_updated_at = updated_at_string(state, user.id).await?;
    // `prompt_for_two_factor` offers WebAuthn unless an OTP code was typed.
    let prompt_scheme = two_factor::scheme_type(
        has_webauthn,
        credentials.otp_attempt.is_some_and(|code| !is_blank(code)),
    );

    let step = two_factor::authenticate_with_two_factor(
        &web.rails_session,
        &two_factor::Attempt {
            email_present,
            password_valid,
            webauthn_enabled: has_webauthn,
            credential_present: credentials.credential.is_some(),
            otp_attempt_present: credentials.otp_attempt.is_some(),
            stored_updated_at: two_factor::attempt_user_updated_at(&web.rails_session),
            user_updated_at: &user_updated_at,
        },
    );

    let prompt = |web: &mut crate::app::controllers::application_controller::Web| {
        two_factor::register_attempt_in_session(&mut web.rails_session, user.id, &user_updated_at);
    };
    match step {
        two_factor::Step::PromptForTwoFactor(_) => {
            prompt(web);
            let rendered = render_two_factor(state, web, prompt_scheme, has_webauthn).await;
            Ok(Filter::Halt(finish_page(web, rendered)))
        }
        two_factor::Step::RestartSession => Ok(Filter::Halt(restart_session(web))),
        two_factor::Step::Otp => {
            let mut redis = state.redis.clone();
            let alert = if check_second_factor_rate_limits(&mut redis, user.id, now).await? {
                RATE_LIMITED_KEY
            } else if valid_otp_attempt(
                state,
                user,
                credentials.otp_attempt.unwrap_or_default(),
                now,
            )
            .await?
            {
                let mut user = user.clone();
                on_authentication_success(state, web, &mut user, OTP, details, false, now).await?;
                return Ok(Filter::SignedIn(user));
            } else {
                on_authentication_failure(state, user.id, OTP, INVALID_OTP_TOKEN, details, now)
                    .await?;
                INVALID_OTP_KEY
            };
            web.flash.set_now(
                crate::support::action_dispatch::flash::ALERT,
                serde_json::Value::String(
                    crate::app::views::views_i18n::t(&web.locale(), alert).to_owned(),
                ),
            );
            prompt(web);
            let rendered = render_two_factor(state, web, prompt_scheme, has_webauthn).await;
            Ok(Filter::Halt(finish_page(web, rendered)))
        }
        two_factor::Step::Webauthn => {
            let credential = credentials
                .credential
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let verified =
                verify_webauthn_credential(state, &web.rails_session, user.id, &credential)
                    .await?
                    .verified;
            let locale = web.locale();
            let response = if verified {
                let mut user = user.clone();
                on_authentication_success(state, web, &mut user, WEBAUTHN, details, false, now)
                    .await?;
                // A JSON request: `stored_location_for` only reads the location.
                let last = stored_location_for(&web.rails_session);
                let path = sign_in_destination(state, &web.routes, &user, last.as_deref()).await?;
                (
                    axum::http::StatusCode::OK,
                    axum::Json(serde_json::json!({ "redirect_path": path })),
                )
                    .into_response()
            } else {
                on_authentication_failure(
                    state,
                    user.id,
                    WEBAUTHN,
                    INVALID_CREDENTIAL,
                    details,
                    now,
                )
                .await?;
                (
                    axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                    axum::Json(serde_json::json!({
                        "error": crate::app::views::views_i18n::t(
                            &locale,
                            "webauthn_credentials.invalid_credential",
                        ),
                    })),
                )
                    .into_response()
            };
            Ok(Filter::Halt(web.finish(response)))
        }
        two_factor::Step::PasswordOnly | two_factor::Step::Nothing => Ok(Filter::Continue),
    }
}

pub async fn render_two_factor(
    state: &crate::AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    scheme: two_factor::SchemeType,
    webauthn_enabled: bool,
) -> crate::error::AppResult<crate::app::views::page::Rendered> {
    use crate::app::views::auth::sessions::two_factor::{self as view, TwoFactor};
    use crate::app::views::page::{self, AuthPage};

    let locale = web.locale();
    let token = web.csrf_token();
    let hosts = state.hosts();

    let contact_email = super::shared::contact_email(state).await?;

    let body = view::render(&TwoFactor {
        locale: &locale,
        url: &web.routes.new_user_session_path(),
        authenticity_token: Some(&token),
        webauthn_enabled,
        scheme_type: scheme.name(),
        site_contact_email: (!contact_email.is_empty()).then_some(contact_email.as_str()),
        two_factor_tag: &page::typescript_tag(state, TWO_FACTOR_ENTRYPOINT),
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = view::page_title(&locale);
    let request = chrome_request(state, web, &locale, &token, None, &hosts.web_domain).await;

    page::render_auth(
        state,
        &request,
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

pub const TWO_FACTOR_ENTRYPOINT: &str = "two_factor_authentication.ts";

pub const RATE_LIMITED_KEY: &str = "users.rate_limited";
pub const INVALID_OTP_KEY: &str = "users.invalid_otp_token";
pub const SESSION_TIMEOUT_KEY: &str = "devise.failure.timeout";
pub const INVALID_SIGN_IN_TOKEN_KEY: &str = "users.invalid_sign_in_token";
pub const SIGNED_IN_KEY: &str = "devise.sessions.signed_in";
pub const DEVISE_FAILURE_INVALID_KEY: &str = "devise.failure.invalid";

pub const WEBAUTHN_CHALLENGE: &str = two_factor::WEBAUTHN_CHALLENGE;

pub const INVALID_CREDENTIAL: &str = "invalid_credential";

pub struct WebauthnOutcome {
    pub verified: bool,
    pub sign_count: Option<u32>,
}

pub async fn verify_webauthn_credential(
    state: &crate::AppState,
    session: &Session,
    user_id: i64,
    credential: &serde_json::Value,
) -> crate::error::AppResult<WebauthnOutcome> {
    use crate::vendor::base64;

    let Some(external_id) = credential.get("id").and_then(serde_json::Value::as_str) else {
        return Ok(WebauthnOutcome {
            verified: false,
            sign_count: None,
        });
    };

    let stored: Option<(String, i64)> = sqlx::query_as(
        "SELECT public_key, sign_count FROM webauthn_credentials \
         WHERE user_id = $1 AND external_id = $2",
    )
    .bind(user_id)
    .bind(external_id)
    .fetch_optional(state.reading())
    .await?;

    let Some((public_key, sign_count)) = stored else {
        return Ok(WebauthnOutcome {
            verified: false,
            sign_count: None,
        });
    };

    let response = credential.get("response");
    let field = |name: &str| {
        response
            .and_then(|response| response.get(name))
            .and_then(serde_json::Value::as_str)
            .and_then(|value| base64::urlsafe_decode64(value).ok())
    };

    let (Some(client_data_json), Some(authenticator_data), Some(signature)) = (
        field("clientDataJSON"),
        field("authenticatorData"),
        field("signature"),
    ) else {
        return Ok(WebauthnOutcome {
            verified: false,
            sign_count: None,
        });
    };

    let Ok(cose) = base64::urlsafe_decode64(&public_key) else {
        return Ok(WebauthnOutcome {
            verified: false,
            sign_count: None,
        });
    };

    let hosts = state.hosts();
    let origins = vec![crate::config::Routes::from_hosts(&hosts)
        .root_url()
        .trim_end_matches('/')
        .to_owned()];
    let challenge = session.get_str(WEBAUTHN_CHALLENGE).unwrap_or_default();

    let outcome = crate::vendor::webauthn::verify(
        &crate::vendor::webauthn::Assertion {
            client_data_json: &client_data_json,
            authenticator_data: &authenticator_data,
            signature: &signature,
        },
        &cose,
        &crate::vendor::webauthn::Expectations {
            challenge,
            origins: &origins,
            rp_id: &crate::vendor::webauthn::rp_id(&hosts.web_domain),
            sign_count,
            user_verification: false,
        },
    );

    match outcome {
        Ok(sign_count) => {
            sqlx::query(
                "UPDATE webauthn_credentials SET sign_count = $3, updated_at = now() \
                 WHERE user_id = $1 AND external_id = $2",
            )
            .bind(user_id)
            .bind(external_id)
            .bind(i64::from(sign_count))
            .execute(state.writing())
            .await?;
            Ok(WebauthnOutcome {
                verified: true,
                sign_count: Some(sign_count),
            })
        }
        Err(_) => Ok(WebauthnOutcome {
            verified: false,
            sign_count: None,
        }),
    }
}
