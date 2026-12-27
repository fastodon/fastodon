use crate::vendor::ruby_string::is_blank;
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::session_activation::SessionActivation;
use crate::models::user::PersistedUser;
use crate::models::user_role::{UserRole, UserRoleRow};
use crate::policies::Actor;
use crate::vendor::message_verifier::{MessageVerifier, Metadata};
use crate::vendor::ruby_json::Node;

pub const SESSION_ID_COOKIE: &str = "_session_id";
pub const SIGNED_COOKIE_SALT: &str = "signed cookie";
pub const SESSION_COOKIE_PURPOSE: &str = "cookie._session_id";

#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub user: PersistedUser,
    pub session: SessionActivation,
    pub role: UserRole,
    pub everyone_permissions: i64,
    pub locale: Option<String>,
}

impl CurrentUser {
    pub fn actor(&self) -> Actor<'_> {
        Actor {
            role: if self.user.disabled {
                &crate::models::user_role::NOBODY
            } else {
                &self.role
            },
            everyone_permissions: self.everyone_permissions,
            current_account_id: Some(self.user.account_id),
            current_user_id: Some(self.user.id),
        }
    }
}

pub async fn authenticate(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    cookie_header: Option<&str>,
    secret_key_base: &str,
    now: DateTime<Utc>,
) -> AppResult<Option<CurrentUser>> {
    authenticate_with(pool, redis, cookie_header, secret_key_base, now, true, None).await
}

pub async fn authenticate_with(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    cookie_header: Option<&str>,
    secret_key_base: &str,
    now: DateTime<Utc>,
    update_user_sign_in: bool,
    remote_ip: Option<&str>,
) -> AppResult<Option<CurrentUser>> {
    let Some(session_id) = session_id(cookie_header, secret_key_base, now) else {
        return Ok(None);
    };
    let Some(mut session) = SessionActivation::find_by_session_id(pool, &session_id).await? else {
        return Ok(None);
    };
    let mut user = PersistedUser::find(pool, session.user_id).await?;
    if update_user_sign_in
        && user
            .current_sign_in_at
            .is_none_or(|at| at < now.naive_utc() - chrono::Duration::hours(24))
    {
        user.update_sign_in(pool, redis, false).await?;
    }
    if let Some(remote_ip) = remote_ip {
        let stored = session
            .ip
            .as_deref()
            .and_then(|ip| ip.split('/').next())
            .and_then(|ip| ip.parse::<std::net::IpAddr>().ok());
        if stored != remote_ip.parse().ok() {
            session.update_ip(pool, now, remote_ip).await?;
        }
    }
    crate::app::controllers::concerns::session_tracking_concern::set_session_activity(
        pool,
        Some(&mut session),
        now,
    )
    .await?;
    let everyone = UserRoleRow::everyone(pool).await?;
    let role = user.role(pool).await?.as_role();
    let locale = user.locale.clone();
    Ok(Some(CurrentUser {
        user,
        session,
        role,
        everyone_permissions: everyone.permissions,
        locale,
    }))
}

pub fn session_id(
    cookie_header: Option<&str>,
    secret_key_base: &str,
    now: DateTime<Utc>,
) -> Option<String> {
    let signed =
        crate::support::action_dispatch::session::cookie_value(cookie_header?, SESSION_ID_COOKIE)?;
    let signed = crate::vendor::rack::unescape_strict(signed, false)?;
    for verifier in [
        MessageVerifier::for_rails_sha256(secret_key_base, SIGNED_COOKIE_SALT),
        MessageVerifier::for_rails(secret_key_base, SIGNED_COOKIE_SALT),
    ] {
        if let Ok(Some(Node::Str(session_id))) =
            verifier.verified_with(&signed, Some(SESSION_COOKIE_PURPOSE), now)
        {
            return Some(session_id);
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionalFailure {
    pub redirect: String,
    pub json_error: &'static str,
    /// The redirect is `mfa_setup_path`, which a controller may give parameters.
    pub missing_2fa: bool,
}

pub async fn require_functional_failure(
    current: &CurrentUser,
    pool: &PgPool,
    routes: &crate::config::Routes,
) -> AppResult<Option<FunctionalFailure>> {
    let row: (bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT a.suspended_at IS NOT NULL,a.memorial,a.moved_to_account_id IS NOT NULL,\
         u.otp_required_for_login,EXISTS(SELECT 1 FROM webauthn_credentials w WHERE w.user_id=u.id) \
         FROM users u JOIN accounts a ON a.id=u.account_id WHERE u.id=$1",
    )
    .bind(current.user.id)
    .fetch_one(pool)
    .await?;
    let user = crate::models::user::User {
        confirmed: current.user.is_confirmed(),
        approved: current.user.approved,
        disabled: current.user.disabled,
        otp_required_for_login: row.3,
        has_webauthn_credentials: row.4,
        invite_id: None,
        role_id: current.user.role_id,
    };
    let account = crate::models::user::AccountState {
        unavailable: row.0,
        memorial: row.1,
        moved: row.2,
    };
    Ok(functional_failure(
        user,
        account,
        current.role.require_2fa,
        routes,
    ))
}

fn functional_failure(
    user: crate::models::user::User,
    account: crate::models::user::AccountState,
    role_requires_2fa: bool,
    routes: &crate::config::Routes,
) -> Option<FunctionalFailure> {
    if user.functional(account, role_requires_2fa) {
        return None;
    }
    let missing_2fa = user.missing_2fa(role_requires_2fa);
    // `mfa_setup_path`.
    let redirect = if missing_2fa {
        routes.settings_otp_authentication_path()
    } else if user.confirmed {
        routes.edit_user_registration_path()
    } else {
        routes.auth_setup_path()
    };
    let json_error = if !user.confirmed {
        "Your login is missing a confirmed e-mail address"
    } else if !user.approved {
        "Your login is currently pending approval"
    } else if user.missing_2fa(role_requires_2fa) {
        "Your account requires two-factor authentication"
    } else {
        "Your login is currently disabled"
    };
    Some(FunctionalFailure {
        redirect,
        json_error,
        missing_2fa,
    })
}

pub fn signed_session_cookie(
    session_id: &str,
    secret_key_base: &str,
    expires_at: DateTime<Utc>,
    secure: bool,
) -> String {
    let verifier = MessageVerifier::for_rails_sha256(secret_key_base, SIGNED_COOKIE_SALT);
    let value = verifier.generate_with(
        &Node::Str(session_id.to_owned()),
        &Metadata {
            purpose: Some(SESSION_COOKIE_PURPOSE.to_owned()),
            expires_at: Some(expires_at),
            expires_in: None,
        },
        Utc::now(),
    );
    let mut cookie = format!(
        "{SESSION_ID_COOKIE}={}; Path=/; Expires={}; HttpOnly; SameSite=Lax",
        crate::vendor::hex::url_encode(&value),
        expires_at.format("%a, %d %b %Y %H:%M:%S GMT")
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

pub fn deleted_session_cookie(secure: bool) -> String {
    let mut cookie = format!(
        "{SESSION_ID_COOKIE}=; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0; HttpOnly; SameSite=Lax"
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `_session_id` cookie as Mastodon 5.0 signs it: PBKDF2-SHA256 key, HMAC-SHA1 digest,
    /// URL-escaped as its `Set-Cookie` sends it.
    #[test]
    fn mastodons_session_cookie_is_read() {
        let cookie = "_session_id=eyJfcmFpbHMiOnsibWVzc2FnZSI6IkltWmpaV1pqTkdNMk56Wm1OalJqT1RVMU5XTmtabVEwTURrMFptSmhOMlZpSWc9PSIsImV4cCI6IjIwMjctMTItMTJUMDQ6MTc6MTQuMDM1WiIsInB1ciI6ImNvb2tpZS5fc2Vzc2lvbl9pZCJ9fQ%3D%3D--e49bd4e414be3428d69812e2d8341673649a4cf0";
        let now = DateTime::parse_from_rfc3339("2026-12-12T08:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            session_id(Some(cookie), "upstream-cookie-secret", now).as_deref(),
            Some("fcefc4c676f64c9555cdfd4094fba7eb")
        );
    }

    #[test]
    fn functional_failures_redirect_and_explain_like_upstream() {
        use crate::models::user::{AccountState, User};
        let user = || User {
            confirmed: true,
            approved: true,
            ..User::default()
        };
        let routes = crate::config::Routes::new("example.test", true);
        assert_eq!(
            functional_failure(user(), AccountState::default(), false, &routes),
            None
        );
        let mfa_failure = functional_failure(user(), AccountState::default(), true, &routes)
            .expect("two-factor authentication is required");
        assert_eq!(
            mfa_failure.json_error,
            "Your account requires two-factor authentication"
        );
        assert_eq!(mfa_failure.redirect, "/settings/otp_authentication");
        let mut pending = user();
        pending.approved = false;
        let pending_failure = functional_failure(pending, AccountState::default(), false, &routes)
            .expect("pending users are not functional");
        assert_eq!(
            pending_failure.json_error,
            "Your login is currently pending approval"
        );
        assert_eq!(pending_failure.redirect, "/auth/edit");
        let mut unconfirmed = user();
        unconfirmed.confirmed = false;
        let unconfirmed_failure =
            functional_failure(unconfirmed, AccountState::default(), false, &routes)
                .expect("unconfirmed users are not functional");
        assert_eq!(
            unconfirmed_failure.json_error,
            "Your login is missing a confirmed e-mail address"
        );
        assert_eq!(unconfirmed_failure.redirect, "/auth/setup");
    }

    const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const RAILS_COOKIE: &str = "eyJfcmFpbHMiOnsiZGF0YSI6InNlc3Npb24tMTIzIiwiZXhwIjoiMjAyNy0wMS0wMVQwMDowMDowMC4wMDBaIiwicHVyIjoiY29va2llLl9zZXNzaW9uX2lkIn19--23b6d1488e46aafed584c2022006aac2b6a23cd7";

    #[test]
    fn rails_signed_session_cookie_is_loaded_from_a_cookie_header() {
        let now = DateTime::parse_from_rfc3339("2026-08-03T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let header = format!(
            "other=x; _session_id={}; final=y",
            crate::vendor::hex::url_encode(RAILS_COOKIE)
        );
        assert_eq!(
            session_id(Some(&header), SECRET, now).as_deref(),
            Some("session-123")
        );
        assert_eq!(
            session_id(
                Some(&header),
                SECRET,
                DateTime::parse_from_rfc3339("2027-01-02T00:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc)
            ),
            None
        );
        assert_eq!(session_id(Some(&header), "wrong", now), None);
    }
}

pub const CACHE_CONTROL: &str = "private, no-store";

pub fn apply_response_headers(headers: &mut axum::http::HeaderMap) {
    headers.insert(
        "cache-control",
        axum::http::HeaderValue::from_static(CACHE_CONTROL),
    );
}

pub struct Session {
    pub current: CurrentUser,
    pub cookie: String,
    pub routes: crate::config::Routes,
}

pub enum Begin {
    Ready(Box<Session>),
    Halt(axum::response::Response),
}

#[derive(Debug)]
pub struct Halted(Box<axum::response::Response>);

impl From<axum::response::Response> for Halted {
    fn from(response: axum::response::Response) -> Self {
        Self(Box::new(response))
    }
}

impl axum::response::IntoResponse for Halted {
    fn into_response(self) -> axum::response::Response {
        *self.0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Guards {
    pub check_self_destruct: bool,
    pub require_functional: bool,
    pub update_user_sign_in: bool,
    pub store_referrer: bool,
}

impl Default for Guards {
    fn default() -> Self {
        Self {
            check_self_destruct: true,
            require_functional: true,
            update_user_sign_in: true,
            store_referrer: false,
        }
    }
}

impl Guards {
    /// `skip_before_action :require_functional!`.
    pub const SKIP_FUNCTIONAL: Self = Self {
        check_self_destruct: true,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: false,
    };

    /// `skip_before_action :require_functional!, unless: :limited_federation_mode?`.
    pub const fn skip_functional_unless(limited_federation_mode: bool) -> Self {
        Self {
            require_functional: limited_federation_mode,
            ..Self::SKIP_FUNCTIONAL
        }
    }

    pub const SKIP_SELF_DESTRUCT_AND_FUNCTIONAL: Self = Self {
        check_self_destruct: false,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: false,
    };

    pub const DEVISE_SKIP_SELF_DESTRUCT_AND_FUNCTIONAL: Self = Self {
        check_self_destruct: false,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: true,
    };
}

pub struct OptionalSession {
    pub current: Option<CurrentUser>,
    pub cookie: Option<String>,
    pub routes: crate::config::Routes,
}

pub async fn begin(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
) -> Begin {
    let session = match begin_optional(state, peer, headers, guards).await {
        Ok(session) => session,
        Err(response) => return Begin::Halt(response.into_response()),
    };

    match (session.current, session.cookie) {
        (Some(current), Some(cookie)) => Begin::Ready(Box::new(Session {
            current,
            cookie,
            routes: session.routes,
        })),
        _ => Begin::Halt(redirect_to(&session.routes.new_user_session_path(), None)),
    }
}

pub async fn begin_optional(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
) -> Result<OptionalSession, Halted> {
    begin_optional_with_format(state, peer, headers, guards, GuardFormat::Any, "").await
}

pub async fn begin_optional_json(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
) -> Result<OptionalSession, Halted> {
    begin_optional_with_format(state, peer, headers, guards, GuardFormat::Json, "").await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardFormat {
    Any,
    Json,
}

async fn begin_optional_with_format(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
    format: GuardFormat,
    controller_name: &str,
) -> Result<OptionalSession, Halted> {
    use crate::config::Routes;

    let hosts = state.hosts();
    let routes = Routes::from_hosts(&hosts);

    let Some(secret) = crate::config::env::presence(&state.env, "SECRET_KEY_BASE") else {
        return Err(halt(
            state,
            crate::error::AppError::Internal("missing secret".into()),
            None,
        )
        .into());
    };

    if guards.check_self_destruct && state.runtime.self_destruct {
        if format == GuardFormat::Json {
            return Err(halt_response(
                crate::app::controllers::concerns::api::error_handling::json_error(
                    axum::http::StatusCode::GONE,
                    "Gone",
                ),
                None,
            )
            .into());
        }
        let optional = OptionalSession {
            current: None,
            cookie: None,
            routes,
        };
        let mut web = web_from_optional(state, headers, secret, optional);
        let response = match render_self_destruct(state, &mut web, controller_name).await {
            Ok(response) => response,
            Err(error) => web.halt(error),
        };
        return Err(response.into());
    }

    let cookie = headers
        .get(axum::http::header::COOKIE)
        .and_then(|value| value.to_str().ok());
    let remote_ip = match crate::support::action_dispatch::remote_ip::for_headers(
        headers,
        peer.map(|peer| peer.ip()),
        &state.env,
    ) {
        Ok(remote_ip) => remote_ip,
        Err(error) => return Err(halt(state, error, None).into()),
    };

    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let current = match authenticate_with(
        state.writing(),
        &mut redis,
        cookie,
        secret,
        now,
        guards.update_user_sign_in,
        Some(&remote_ip),
    )
    .await
    {
        Ok(current) => current,
        Err(error) => return Err(halt(state, error, None).into()),
    };

    let refreshed = current.as_ref().map(|current| {
        signed_session_cookie(
            &current.session.session_id,
            secret,
            now + chrono::Duration::days(365),
            hosts.use_https,
        )
    });

    let Some(current) = current else {
        return Ok(OptionalSession {
            current: None,
            cookie: None,
            routes,
        });
    };

    let refreshed = refreshed.expect("authenticated sessions have refreshed cookies");

    if guards.require_functional {
        match require_functional_failure(&current, state.writing(), &routes).await {
            Ok(Some(failure)) if format == GuardFormat::Json => {
                return Err(halt_response(
                    crate::app::controllers::concerns::api::error_handling::json_error(
                        axum::http::StatusCode::FORBIDDEN,
                        failure.json_error,
                    ),
                    Some(&refreshed),
                )
                .into());
            }
            Ok(Some(failure)) => {
                return Err(redirect_to(&failure.redirect, Some(&refreshed)).into())
            }
            Ok(None) => {}
            Err(error) => return Err(halt(state, error, Some(&refreshed)).into()),
        }
    }

    Ok(OptionalSession {
        current: Some(current),
        cookie: Some(refreshed),
        routes,
    })
}

pub struct Web {
    pub current: Option<CurrentUser>,
    pub rails_session: crate::support::action_dispatch::session::Session,
    pub flash: crate::support::action_dispatch::flash::FlashHash,
    pub cookie: Option<String>,
    pub routes: crate::config::Routes,
    pub secret_key_base: String,
    pub secure: bool,
    pub state: crate::AppState,
}

impl Web {
    /// `current_user`, which every action behind `authenticate_user!` has.
    pub fn current_user(&self) -> crate::error::AppResult<&CurrentUser> {
        self.current
            .as_ref()
            .ok_or_else(|| crate::error::AppError::Internal("missing user".to_owned()))
    }

    /// `ApplicationHelper#within_authorization_flow?`: the stored location
    /// (`session[:user_return_to]`) routes to `oauth/authorizations`.
    ///
    /// Deviation: Rails' `recognize_path` raises `ActionController::RoutingError` for a stored
    /// location no route matches; here it counts as outside the flow.
    pub fn within_authorization_flow(&self) -> bool {
        let Some(url) = crate::app::controllers::auth::sessions_controller::stored_location_for(
            &self.rails_session,
        )
        .filter(|url| !crate::vendor::ruby_string::is_blank(url)) else {
            return false;
        };
        let recognized = crate::config::route_recognition::recognize_path(&url, "GET");
        crate::app::helpers::application_helper::within_authorization_flow(
            recognized
                .as_ref()
                .and_then(|params| params.get("controller"))
                .map(String::as_str),
        )
    }

    pub fn signed_in(&self) -> bool {
        self.current.is_some()
    }

    pub fn locale(&self) -> String {
        crate::app::controllers::concerns::localized::set_current_user_locale(
            self.current
                .as_ref()
                .and_then(|current| current.locale.as_deref()),
        );
        crate::app::controllers::concerns::localized::current_locale(&self.state.env)
    }

    pub fn csrf_token(&mut self) -> String {
        use crate::vendor::request_forgery_protection as csrf;

        let stored = match self.rails_session.get_str(csrf::SESSION_KEY) {
            Some(stored) => stored.to_owned(),
            None => {
                let token = csrf::generate_csrf_token();
                self.rails_session
                    .set(csrf::SESSION_KEY, serde_json::Value::String(token.clone()));
                token
            }
        };
        let real = csrf::decode_csrf_token(&stored).unwrap_or_default();
        csrf::form_authenticity_token(&real)
    }

    pub fn valid_authenticity_token(
        &self,
        submitted: Option<&str>,
        request_path: &str,
        request_method: &str,
    ) -> bool {
        use crate::vendor::request_forgery_protection as csrf;

        let Some(submitted) = submitted else {
            return false;
        };
        let Some(stored) = self.rails_session.get_str(csrf::SESSION_KEY) else {
            return false;
        };
        let Some(real) = csrf::decode_csrf_token(stored) else {
            return false;
        };
        csrf::valid_authenticity_token(&real, submitted, request_path, request_method)
    }

    pub fn finish(
        &mut self,
        response: impl axum::response::IntoResponse,
    ) -> axum::response::Response {
        let mut response = finish(response.into_response(), self.cookie.as_deref());
        self.flash.commit(&mut self.rails_session);
        if let Some(cookie) =
            self.rails_session
                .to_cookie(&self.secret_key_base, self.secure, chrono::Utc::now())
        {
            if let Ok(value) = axum::http::HeaderValue::from_str(&cookie) {
                response
                    .headers_mut()
                    .append(axum::http::header::SET_COOKIE, value);
            }
        }
        response
    }

    pub fn redirect_to(&mut self, path: &str) -> axum::response::Response {
        let response = redirect_to(path, None);
        self.finish(response)
    }

    pub fn halt(&mut self, error: crate::error::AppError) -> axum::response::Response {
        use crate::app::controllers::concerns::error_responses;

        let response = error_responses::respond_with_error(
            &self.state,
            self.current
                .as_ref()
                .and_then(|current| current.locale.as_deref()),
            &error,
        );
        self.finish(response)
    }

    pub fn respond(
        &mut self,
        result: crate::error::AppResult<axum::response::Response>,
    ) -> axum::response::Response {
        result.unwrap_or_else(|error| self.halt(error))
    }
}

/// A `before_action` that halted: the value it began, or return the response it rendered
/// (as `Ok` with `=> Ok`, from an action that returns `AppResult<Response>`).
#[macro_export]
macro_rules! or_respond {
    ($begun:expr) => {
        match $begun {
            Ok(value) => value,
            Err(halted) => return axum::response::IntoResponse::into_response(halted),
        }
    };
    ($begun:expr => Ok) => {
        match $begun {
            Ok(value) => value,
            Err(halted) => return Ok(halted),
        }
    };
}

pub async fn begin_web(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
) -> Result<Web, Halted> {
    begin_web_with_format(state, peer, headers, guards, GuardFormat::Any, "").await
}

pub async fn begin_web_for_controller(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
    controller_name: &str,
) -> Result<Web, Halted> {
    begin_web_with_format(
        state,
        peer,
        headers,
        guards,
        GuardFormat::Any,
        controller_name,
    )
    .await
}

pub async fn begin_web_json(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
) -> Result<Web, Halted> {
    begin_web_with_format(state, peer, headers, guards, GuardFormat::Json, "").await
}

async fn begin_web_with_format(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &axum::http::HeaderMap,
    guards: Guards,
    format: GuardFormat,
    controller_name: &str,
) -> Result<Web, Halted> {
    let secret = crate::config::env::presence(&state.env, "SECRET_KEY_BASE").ok_or_else(|| {
        halt(
            state,
            crate::error::AppError::Internal("missing secret".into()),
            None,
        )
    })?;

    let optional =
        begin_optional_with_format(state, peer, headers, guards, format, controller_name).await?;
    let mut web = web_from_optional(state, headers, secret, optional);
    if guards.store_referrer {
        store_referrer(&mut web, headers);
    }
    Ok(web)
}

pub const STORE_REFERRER_EXCLUDED_PREFIXES: [&str; 3] = [
    "/auth",
    "/settings/two_factor_authentication",
    "/settings/otp_authentication",
];

pub fn referrer_location(referer: &str, request_host: &str, request_port: u32) -> Option<String> {
    if referer.is_empty() {
        return None;
    }
    let uri = crate::vendor::ruby_uri::parse(referer).ok()?;
    let path = uri.path.as_deref()?;
    if STORE_REFERRER_EXCLUDED_PREFIXES
        .iter()
        .any(|prefix| path.starts_with(prefix))
    {
        return None;
    }
    let scheme = uri
        .scheme
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let port = uri.port.unwrap_or(match scheme.as_str() {
        "https" => 443,
        _ => 80,
    });
    if uri.host.as_deref() != Some(request_host) || port != request_port {
        return None;
    }
    Some(uri.to_s())
}

fn store_referrer(web: &mut Web, headers: &axum::http::HeaderMap) {
    let Some(referer) = headers
        .get(axum::http::header::REFERER)
        .and_then(|value| value.to_str().ok())
    else {
        return;
    };
    if is_blank(referer) {
        return;
    }
    let authority = headers
        .get(axum::http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => {
            (host, port.parse::<u32>().unwrap_or(0))
        }
        _ => (authority, if web.secure { 443 } else { 80 }),
    };
    if let Some(location) = referrer_location(referer, host, port) {
        crate::app::controllers::auth::sessions_controller::store_location_for(
            &mut web.rails_session,
            Some(&location),
        );
    }
}

fn web_from_optional(
    state: &crate::AppState,
    headers: &axum::http::HeaderMap,
    secret: &str,
    optional: OptionalSession,
) -> Web {
    use crate::support::action_dispatch::flash::FlashHash;
    use crate::support::action_dispatch::session::Session as RailsSession;

    let hosts = state.hosts();
    let cookie_header = headers
        .get(axum::http::header::COOKIE)
        .and_then(|value| value.to_str().ok());
    let rails_session = RailsSession::load(cookie_header, secret, chrono::Utc::now());
    let flash = FlashHash::from_session(&rails_session);

    crate::app::controllers::concerns::localized::set_current_user_locale(
        optional
            .current
            .as_ref()
            .and_then(|current| current.locale.as_deref()),
    );

    Web {
        current: optional.current,
        rails_session,
        flash,
        cookie: optional.cookie,
        routes: optional.routes,
        secret_key_base: secret.to_owned(),
        secure: hosts.use_https,
        state: state.clone(),
    }
}

async fn render_self_destruct(
    state: &crate::AppState,
    web: &mut Web,
    controller_name: &str,
) -> AppResult<axum::response::Response> {
    use axum::response::IntoResponse;

    let hosts = state.hosts();
    let locale = web.locale();
    let token = web.csrf_token();
    let user = crate::app::views::page::UserChrome::for_web(state, web).await?;
    let login = crate::app::controllers::auth::shared::login_link(state, web, &locale);
    let body = crate::app::views::errors::self_destruct::render(
        &crate::app::views::errors::self_destruct::SelfDestruct {
            locale: &locale,
            domain: &hosts.local_domain,
            user_signed_in: web.current.is_some(),
            controller_name,
            login_link: &login,
            edit_user_registration_path: &web.routes.edit_user_registration_path(),
            new_user_password_path: &web.routes.new_user_password_path(),
            destroy_user_session_path: &web.routes.destroy_user_session_path(),
        },
    );
    let flashes = crate::app::views::application::flashes::render(&web.flash.to_map());
    let page_title = crate::app::views::errors::self_destruct::page_title(&locale);
    let rendered = crate::app::views::page::render_auth(
        state,
        &crate::app::views::page::Request::new(&locale, user.as_ref(), &token, &hosts.web_domain),
        &crate::app::views::page::AuthPage {
            page_title: Some(&page_title),
            body: &body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: None,
        },
    )
    .await?;
    let mut response = rendered.into_response();
    *response.status_mut() = axum::http::StatusCode::GONE;
    Ok(web.finish(response))
}

pub fn redirect_to(path: &str, cookie: Option<&str>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut response = axum::http::StatusCode::FOUND.into_response();
    if let Ok(location) = axum::http::HeaderValue::from_str(path) {
        response
            .headers_mut()
            .insert(axum::http::header::LOCATION, location);
    }
    finish(response, cookie)
}

pub fn halt(
    state: &crate::AppState,
    error: crate::error::AppError,
    cookie: Option<&str>,
) -> axum::response::Response {
    let response =
        crate::app::controllers::concerns::error_responses::respond_with_error(state, None, &error);
    halt_response(response, cookie)
}

fn halt_response(
    response: axum::response::Response,
    cookie: Option<&str>,
) -> axum::response::Response {
    finish(response, cookie)
}

pub fn finish(
    mut response: axum::response::Response,
    cookie: Option<&str>,
) -> axum::response::Response {
    apply_response_headers(response.headers_mut());
    if let Some(cookie) = cookie {
        if let Ok(value) = axum::http::HeaderValue::from_str(cookie) {
            response
                .headers_mut()
                .append(axum::http::header::SET_COOKIE, value);
        }
    }
    response
}

#[cfg(test)]
mod referrer_tests {
    use super::referrer_location;

    #[test]
    fn only_same_origin_referrers_outside_the_auth_paths_are_stored() {
        assert_eq!(
            referrer_location("https://example.test/@alice", "example.test", 443),
            Some("https://example.test/@alice".to_owned())
        );
        assert_eq!(
            referrer_location("https://example.test/tags/a?b=c#d", "example.test", 443),
            Some("https://example.test/tags/a?b=c#d".to_owned())
        );
        assert_eq!(
            referrer_location("https://example.test:443/a", "example.test", 443),
            Some("https://example.test/a".to_owned())
        );
        assert_eq!(
            referrer_location("https://example.test:8443/@alice", "example.test", 443),
            None
        );
        assert_eq!(
            referrer_location("https://other.test/@alice", "example.test", 443),
            None
        );
        assert_eq!(
            referrer_location("https://example.test/auth/sign_in", "example.test", 443),
            None
        );
        assert_eq!(
            referrer_location(
                "https://example.test/settings/two_factor_authentication/confirmation/new",
                "example.test",
                443
            ),
            None
        );
        assert_eq!(
            referrer_location(
                "https://example.test/settings/otp_authentication",
                "example.test",
                443
            ),
            None
        );
        assert_eq!(
            referrer_location("mailto:alice@example.test", "example.test", 443),
            None
        );
        assert_eq!(
            referrer_location("http://exa mple.test/x", "example.test", 443),
            None
        );
        assert_eq!(referrer_location("", "example.test", 443), None);
    }
}
