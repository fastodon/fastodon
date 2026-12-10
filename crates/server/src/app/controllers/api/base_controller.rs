use crate::models::user::{AccountState, User};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use chrono::{NaiveDateTime, Utc};

use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
}

pub fn parse_id(id: &str) -> AppResult<i64> {
    id.parse::<i64>().map_err(|_| AppError::NotFound)
}

#[derive(Clone)]
pub struct CurrentUser {
    pub token_id: i64,
    pub user_id: i64,
    pub account_id: i64,
    pub application_id: Option<i64>,
    pub scopes: Vec<String>,
    pub user: User,
    pub account: AccountState,
    pub role_requires_2fa: bool,
    pub locale: Option<String>,
    require_user_after_scope: bool,
    /// Signed in with the session cookie, not a token: there is no `doorkeeper_token`.
    session: bool,
}

#[derive(sqlx::FromRow)]
struct SessionUserRow {
    user_id: i64,
    account_id: i64,
    confirmed: bool,
    approved: bool,
    disabled: bool,
    otp_required_for_login: bool,
    has_webauthn: bool,
    invite_id: Option<i64>,
    role_id: Option<i64>,
    locale: Option<String>,
    account_suspended: bool,
    account_memorial: bool,
    account_moved: bool,
    role_require_2fa: bool,
}

#[derive(sqlx::FromRow)]
struct AuthRow {
    token_id: i64,
    token_revoked_at: Option<NaiveDateTime>,
    token_expires_in: Option<i32>,
    token_created_at: NaiveDateTime,
    token_last_used_at: Option<NaiveDateTime>,
    token_scopes: Option<String>,
    user_id: i64,
    account_id: i64,
    application_id: Option<i64>,
    current_sign_in_at: Option<NaiveDateTime>,
    confirmed: bool,
    approved: bool,
    disabled: bool,
    otp_required_for_login: bool,
    has_webauthn: bool,
    invite_id: Option<i64>,
    role_id: Option<i64>,
    locale: Option<String>,
    account_suspended: bool,
    account_memorial: bool,
    account_moved: bool,
    role_require_2fa: bool,
}

impl CurrentUser {
    pub fn require_scope(&self, required: &[&str]) -> Result<(), AppError> {
        // `authorize_if_got_token!` checks scopes only when the request has a token.
        if self.session {
            return Ok(());
        }
        let ok = required.iter().any(|need| {
            self.scopes.iter().any(|have| {
                have == need
                    || need
                        .split_once(':')
                        .is_some_and(|(access, _term)| have == access)
            })
        });
        if ok {
            if self.require_user_after_scope {
                self.require_user()
            } else {
                Ok(())
            }
        } else {
            Err(AppError::Forbidden(
                "This action is outside the authorized scopes".to_owned(),
            ))
        }
    }

    pub async fn authenticate(headers: &HeaderMap, state: &AppState) -> Result<Self, AppError> {
        Self::authenticate_from(headers, state, None).await
    }

    pub async fn authenticate_from(
        headers: &HeaderMap,
        state: &AppState,
        remote_ip: Option<&str>,
    ) -> Result<Self, AppError> {
        let current = Self::authenticate_token(headers, state, remote_ip).await?;
        current.require_base_callbacks(state.runtime.config.limited_federation_mode)?;
        Ok(current)
    }

    /// The token's user, after `require_not_suspended!` but without `require_functional!`
    /// (`skip_before_action :require_functional!`).
    pub async fn authenticate_skipping_functional(
        headers: &HeaderMap,
        state: &AppState,
        remote_ip: Option<&str>,
    ) -> Result<Self, AppError> {
        let current = Self::authenticate_token(headers, state, remote_ip).await?;
        current.require_not_suspended()?;
        Ok(current)
    }

    async fn authenticate_token(
        headers: &HeaderMap,
        state: &AppState,
        remote_ip: Option<&str>,
    ) -> Result<Self, AppError> {
        let token = bearer_token(headers)
            .map(str::to_owned)
            .ok_or_else(|| AppError::Unauthorized("The access token is invalid".to_owned()))?;

        let row: Option<AuthRow> = sqlx::query_as::<_, AuthRow>(
            "SELECT \
               t.id                AS token_id, \
               t.revoked_at        AS token_revoked_at, \
               t.expires_in        AS token_expires_in, \
               t.created_at        AS token_created_at, \
               t.last_used_at      AS token_last_used_at, \
               t.scopes            AS token_scopes, \
               COALESCE(u.id, 0)   AS user_id, \
               COALESCE(u.account_id, 0) AS account_id, \
               t.application_id    AS application_id, \
               u.current_sign_in_at AS current_sign_in_at, \
               (u.confirmed_at IS NOT NULL) AS confirmed, \
               COALESCE(u.approved, FALSE) AS approved, \
               COALESCE(u.disabled, FALSE) AS disabled, \
               COALESCE(u.otp_required_for_login, FALSE) AS otp_required_for_login, \
               EXISTS(SELECT 1 FROM webauthn_credentials w WHERE w.user_id = u.id) AS has_webauthn, \
               u.invite_id         AS invite_id, \
               u.role_id           AS role_id, \
               u.locale            AS locale, \
               (a.suspended_at IS NOT NULL) AS account_suspended, \
               COALESCE(a.memorial, FALSE) AS account_memorial, \
               (a.moved_to_account_id IS NOT NULL) AS account_moved, \
               COALESCE(r.require_2fa, false) AS role_require_2fa \
             FROM oauth_access_tokens t \
             LEFT JOIN users u ON u.id = t.resource_owner_id \
             LEFT JOIN accounts a ON a.id = u.account_id \
             LEFT JOIN user_roles r ON r.id = u.role_id \
             WHERE t.token = $1",
        )
        .bind(&token)
        .fetch_optional(state.writing())
        .await?;

        let row =
            row.ok_or_else(|| AppError::Unauthorized("The access token is invalid".to_owned()))?;

        let now = Utc::now().naive_utc();
        let revoked = row.token_revoked_at.is_some_and(|at| at <= now);
        let expired = row.token_expires_in.is_some_and(|secs| {
            row.token_created_at + chrono::Duration::seconds(secs as i64) < now
        });
        if revoked || expired {
            return Err(AppError::Unauthorized(
                "The access token is invalid".to_owned(),
            ));
        }

        let user = User {
            confirmed: row.confirmed,
            approved: row.approved,
            disabled: row.disabled,
            otp_required_for_login: row.otp_required_for_login,
            has_webauthn_credentials: row.has_webauthn,
            invite_id: row.invite_id,
            role_id: row.role_id,
        };
        let account = AccountState {
            unavailable: row.account_suspended,
            memorial: row.account_memorial,
            moved: row.account_moved,
        };
        if row.user_id != 0
            && row
                .current_sign_in_at
                .is_none_or(|at| at < now - chrono::Duration::hours(24))
        {
            let mut persisted =
                crate::models::user::PersistedUser::find(state.writing(), row.user_id).await?;
            let mut redis = state.redis.clone();
            persisted
                .update_sign_in(
                    state.writing(),
                    &mut redis,
                    false,
                    crate::models::user::active_duration_days(),
                )
                .await?;
        }

        if let Some(remote_ip) = remote_ip {
            if row
                .token_last_used_at
                .is_none_or(|at| at < now - chrono::Duration::hours(24))
            {
                let mut redis = state.redis.clone();
                crate::app::lib::access_token_extension::update_last_used(
                    state.writing(),
                    &mut redis,
                    row.token_id,
                    now,
                    remote_ip,
                )
                .await?;
            }
        }

        let scopes = row
            .token_scopes
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect();

        let current = CurrentUser {
            token_id: row.token_id,
            user_id: row.user_id,
            account_id: row.account_id,
            application_id: row.application_id,
            scopes,
            user,
            account,
            role_requires_2fa: row.role_require_2fa,
            locale: row.locale,
            require_user_after_scope: false,
            session: false,
        };

        crate::app::controllers::concerns::localized::set_current_user_locale(
            current.locale.as_deref(),
        );

        Ok(current)
    }

    /// `current_user` without a token: `Api::BaseController#current_user` falls back to the
    /// session's user (`current_resource_owner || super`), as the web frontend's `api(false)`
    /// requests sign in. A request that fails `verified_request?` has a null session
    /// (`protect_from_forgery with: :null_session`), so no user.
    async fn from_session(parts: &Parts, state: &AppState) -> Result<Option<Self>, AppError> {
        let Some(cookie) = parts
            .headers
            .get(axum::http::header::COOKIE)
            .and_then(|value| value.to_str().ok())
        else {
            return Ok(None);
        };
        if !crate::app::controllers::concerns::request_forgery_protection::session_request_verified(
            state,
            &parts.headers,
            &parts.method,
            parts.uri.path(),
        ) {
            return Ok(None);
        }
        let Some(secret) = crate::config::env::presence(&state.env, "SECRET_KEY_BASE") else {
            return Ok(None);
        };
        let remote_ip = remote_ip_of(parts, &state.env)?;
        let mut redis = state.redis.clone();
        let Some(session) = crate::app::controllers::application_controller::authenticate_with(
            state.writing(),
            &mut redis,
            Some(cookie),
            secret,
            Utc::now(),
            false,
            Some(&remote_ip),
        )
        .await?
        else {
            return Ok(None);
        };

        let row: Option<SessionUserRow> = sqlx::query_as::<_, SessionUserRow>(
            "SELECT \
               u.id                AS user_id, \
               u.account_id        AS account_id, \
               (u.confirmed_at IS NOT NULL) AS confirmed, \
               COALESCE(u.approved, FALSE) AS approved, \
               COALESCE(u.disabled, FALSE) AS disabled, \
               COALESCE(u.otp_required_for_login, FALSE) AS otp_required_for_login, \
               EXISTS(SELECT 1 FROM webauthn_credentials w WHERE w.user_id = u.id) AS has_webauthn, \
               u.invite_id         AS invite_id, \
               u.role_id           AS role_id, \
               u.locale            AS locale, \
               (a.suspended_at IS NOT NULL) AS account_suspended, \
               COALESCE(a.memorial, FALSE) AS account_memorial, \
               (a.moved_to_account_id IS NOT NULL) AS account_moved, \
               COALESCE(r.require_2fa, false) AS role_require_2fa \
             FROM users u \
             LEFT JOIN accounts a ON a.id = u.account_id \
             LEFT JOIN user_roles r ON r.id = u.role_id \
             WHERE u.id = $1",
        )
        .bind(session.user.id)
        .fetch_optional(state.writing())
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };

        let current = CurrentUser {
            token_id: 0,
            user_id: row.user_id,
            account_id: row.account_id,
            application_id: None,
            scopes: Vec::new(),
            user: User {
                confirmed: row.confirmed,
                approved: row.approved,
                disabled: row.disabled,
                otp_required_for_login: row.otp_required_for_login,
                has_webauthn_credentials: row.has_webauthn,
                invite_id: row.invite_id,
                role_id: row.role_id,
            },
            account: AccountState {
                unavailable: row.account_suspended,
                memorial: row.account_memorial,
                moved: row.account_moved,
            },
            role_requires_2fa: row.role_require_2fa,
            locale: row.locale,
            require_user_after_scope: false,
            session: true,
        };
        current.require_base_callbacks(state.runtime.config.limited_federation_mode)?;
        crate::app::controllers::concerns::localized::set_current_user_locale(
            current.locale.as_deref(),
        );
        Ok(Some(current))
    }

    pub fn functional(&self) -> bool {
        self.user.functional(self.account, self.role_requires_2fa)
    }

    pub fn functional_or_moved(&self) -> bool {
        self.user
            .functional_or_moved(self.account, self.role_requires_2fa)
    }

    pub fn require_user(&self) -> Result<(), AppError> {
        if self.user_id == 0 {
            return Err(AppError::RawValidation(
                "This method requires an authenticated user".to_owned(),
            ));
        }
        if !self.user.confirmed {
            return Err(AppError::Forbidden(
                "Your login is missing a confirmed e-mail address".to_owned(),
            ));
        }
        if !self.user.approved {
            return Err(AppError::Forbidden(
                "Your login is currently pending approval".to_owned(),
            ));
        }
        // Mastodon 5 switches on `nonfunctional_reason`, which a moved account does not have.
        if !self.functional_or_moved() {
            return Err(AppError::Forbidden(
                "Your login is currently disabled".to_owned(),
            ));
        }
        Ok(())
    }

    pub fn require_authenticated_user(&self) -> Result<(), AppError> {
        if self.user_id == 0 {
            return Err(AppError::Unauthorized(UNAUTHENTICATED_MESSAGE.to_owned()));
        }
        Ok(())
    }

    pub fn require_functional(&self) -> Result<(), AppError> {
        if self.functional() {
            return Ok(());
        }
        self.require_user()
    }

    fn require_base_callbacks(&self, limited_federation_mode: bool) -> Result<(), AppError> {
        if self.user_id != 0 && limited_federation_mode {
            self.require_functional()?;
        }
        self.require_not_suspended()
    }

    fn require_not_suspended(&self) -> Result<(), AppError> {
        if self.account.unavailable {
            return Err(AppError::Forbidden(
                "Your login is currently disabled".to_owned(),
            ));
        }
        Ok(())
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let remote_ip = remote_ip_of(parts, &state.env)?;
        let mut current = Self::authenticate_from(&parts.headers, state, Some(&remote_ip)).await?;
        current.require_user_after_scope = true;
        Ok(current)
    }
}

pub fn remote_ip_of(parts: &Parts, env: &crate::config::Env) -> AppResult<String> {
    use crate::support::action_dispatch::request::HeadersEnv;
    let peer = parts
        .extensions
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|info| info.0);
    HeadersEnv(crate::support::action_dispatch::request::RequestEnv::build(
        parts,
        Vec::new(),
        peer,
    ))
    .0
    .remote_ip(env)
}

pub const UNAUTHENTICATED_MESSAGE: &str = "This method requires an authenticated user";

pub fn disallow_unauthenticated_api_access(
    env: &crate::config::Env,
    limited_federation_mode: bool,
) -> bool {
    crate::config::env::is_true(env, "DISALLOW_UNAUTHENTICATED_API_ACCESS")
        || limited_federation_mode
}

pub fn skips_require_authenticated_user(
    method: &axum::http::Method,
    path: &str,
    limited_federation_mode: bool,
) -> bool {
    match path {
        "/api/oembed" | "/api/v1/apps" | "/api/v1/instance" | "/api/v2/instance" => true,
        "/api/v1/accounts" => method == axum::http::Method::POST,
        "/api/v1/peers/search" => !limited_federation_mode,
        _ if path.starts_with("/api/v1/instance/") => !limited_federation_mode,
        _ => path.starts_with("/invite/"),
    }
}

pub async fn require_authenticated_user_layer(
    axum::extract::State(state): axum::extract::State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let limited_federation_mode = state.runtime.config.limited_federation_mode;
    if !disallow_unauthenticated_api_access(&state.env, limited_federation_mode)
        || skips_require_authenticated_user(
            request.method(),
            request.uri().path(),
            limited_federation_mode,
        )
    {
        return next.run(request).await;
    }

    match CurrentUser::authenticate(request.headers(), &state).await {
        Ok(current) if current.require_authenticated_user().is_ok() => next.run(request).await,
        Err(AppError::Forbidden(message)) => AppError::Forbidden(message).into_response(),
        Err(_) => AppError::Unauthorized(UNAUTHENTICATED_MESSAGE.to_owned()).into_response(),
        Ok(_) => AppError::Unauthorized(UNAUTHENTICATED_MESSAGE.to_owned()).into_response(),
    }
}

pub async fn require_admin_permissions_layer(
    axum::extract::State(state): axum::extract::State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let (parts, body) = request.into_parts();
    match require_admin_permissions(&state, &parts).await {
        Ok(()) => {
            next.run(axum::extract::Request::from_parts(parts, body))
                .await
        }
        Err(error) => error.into_response(),
    }
}

async fn require_admin_permissions(state: &AppState, parts: &Parts) -> AppResult<()> {
    let token = bearer_token(&parts.headers);
    let owner: Option<(i64, i64, Option<i64>, bool, bool)> = match token {
        Some(token) => {
            sqlx::query_as(
                "SELECT u.account_id, u.id, u.role_id, u.disabled, \
                 (a.suspended_at IS NOT NULL OR a.requested_deletion_at IS NOT NULL) \
                 FROM oauth_access_tokens t JOIN users u ON u.id = t.resource_owner_id \
                 JOIN accounts a ON a.id = u.account_id WHERE t.token = $1",
            )
            .bind(token)
            .fetch_optional(state.reading())
            .await?
        }
        // Without a token, `current_user` is the session's user, as for the dashboard's
        // `api(false)` requests.
        None => CurrentUser::from_session(parts, state)
            .await?
            .map(|current| {
                (
                    current.account_id,
                    current.user_id,
                    current.user.role_id,
                    current.user.disabled,
                    false,
                )
            }),
    };
    let pundit = match owner {
        Some((_, _, _, _, true)) => {
            return Err(AppError::Forbidden(
                "Your login is currently disabled".to_owned(),
            ))
        }
        Some((account_id, user_id, role_id, false, false)) => {
            crate::app::controllers::concerns::authorization::PunditUser::load(
                state.reading(),
                Some(account_id),
                Some(user_id),
                role_id,
            )
            .await?
        }
        Some((account_id, user_id, _, true, false)) => {
            crate::app::controllers::concerns::authorization::PunditUser::nobody(
                Some(account_id),
                Some(user_id),
            )
        }
        None => crate::app::controllers::concerns::authorization::PunditUser::nobody(None, None),
    };
    // `Admin::PermissionsConcern#require_moderator_or_admin_permissions` calls `forbidden`, not
    // `authorize`: `respond_with_error(403)` renders the status text.
    if crate::policies::admin_base::access(&pundit.actor()) {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            crate::vendor::rack::http_status_message(403).to_owned(),
        ))
    }
}

pub async fn check_self_destruct_layer(
    axum::extract::State(state): axum::extract::State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if !state.runtime.self_destruct {
        return next.run(request).await;
    }

    let peer = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|info| info.0);
    let headers = request.headers();
    let negotiation = crate::support::action_dispatch::mime::Negotiation::from_headers(
        headers,
        request.uri().path(),
        None,
    );
    let wants_json = crate::support::action_dispatch::mime::formats(&negotiation)
        .first()
        .and_then(|format| format.symbol.as_deref())
        == Some("json");
    let guards = crate::app::controllers::application_controller::Guards {
        check_self_destruct: true,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: false,
    };
    let result = if wants_json {
        crate::app::controllers::application_controller::begin_optional_json(
            &state, peer, headers, guards,
        )
        .await
    } else {
        crate::app::controllers::application_controller::begin_optional(
            &state, peer, headers, guards,
        )
        .await
    };
    match result {
        Err(response) => response.into_response(),
        Ok(_) => crate::app::controllers::application_controller::halt(
            &state,
            AppError::Status(410),
            None,
        ),
    }
}

pub struct OptionalCurrentUser(pub Option<CurrentUser>);

impl OptionalCurrentUser {
    pub fn require_scope(&self, required: &[&str]) -> Result<(), AppError> {
        self.0
            .as_ref()
            .map_or(Ok(()), |current| current.require_scope(required))
    }

    pub fn resource_owner(&self) -> Option<&CurrentUser> {
        self.0.as_ref().filter(|current| current.user_id != 0)
    }

    pub fn into_resource_owner(self) -> Option<CurrentUser> {
        self.0.filter(|current| current.user_id != 0)
    }
}

pub struct AccessToken(pub CurrentUser);

impl std::ops::Deref for AccessToken {
    type Target = CurrentUser;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl FromRequestParts<AppState> for OptionalCurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .is_none()
        {
            return CurrentUser::from_session(parts, state).await.map(Self);
        }
        let remote_ip = remote_ip_of(parts, &state.env)?;
        CurrentUser::authenticate_from(&parts.headers, state, Some(&remote_ip))
            .await
            .map(|user| Self(Some(user)))
    }
}

impl FromRequestParts<AppState> for AccessToken {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let remote_ip = remote_ip_of(parts, &state.env)?;
        CurrentUser::authenticate_from(&parts.headers, state, Some(&remote_ip))
            .await
            .map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current_user() -> CurrentUser {
        CurrentUser {
            token_id: 1,
            user_id: 2,
            account_id: 3,
            application_id: None,
            scopes: Vec::new(),
            user: User {
                confirmed: true,
                approved: true,
                disabled: false,
                otp_required_for_login: false,
                has_webauthn_credentials: false,
                invite_id: None,
                role_id: None,
            },
            account: AccountState::default(),
            role_requires_2fa: false,
            locale: None,
            require_user_after_scope: false,
            session: false,
        }
    }

    #[test]
    fn the_gate_is_the_env_flag_or_limited_federation() {
        let mut env = crate::config::Env::new();
        assert!(!disallow_unauthenticated_api_access(&env, false));
        assert!(disallow_unauthenticated_api_access(&env, true));
        env.insert(
            "DISALLOW_UNAUTHENTICATED_API_ACCESS".to_owned(),
            "true".to_owned(),
        );
        assert!(disallow_unauthenticated_api_access(&env, false));
    }

    #[test]
    fn only_the_controllers_that_skip_upstream_are_exempt() {
        use axum::http::Method;
        assert!(skips_require_authenticated_user(
            &Method::GET,
            "/api/oembed",
            false
        ));
        assert!(skips_require_authenticated_user(
            &Method::POST,
            "/api/v1/apps",
            false
        ));
        assert!(skips_require_authenticated_user(
            &Method::POST,
            "/api/v1/accounts",
            false
        ));
        assert!(!skips_require_authenticated_user(
            &Method::GET,
            "/api/v1/accounts",
            false
        ));
        assert!(skips_require_authenticated_user(
            &Method::GET,
            "/api/v1/instance/rules",
            false
        ));
        assert!(skips_require_authenticated_user(
            &Method::GET,
            "/invite/abc.json",
            false
        ));
        assert!(!skips_require_authenticated_user(
            &Method::GET,
            "/api/v1/timelines/public",
            false
        ));
        assert!(skips_require_authenticated_user(
            &Method::GET,
            "/api/v1/instance",
            true
        ));
        assert!(!skips_require_authenticated_user(
            &Method::GET,
            "/api/v1/instance/rules",
            true
        ));
        assert!(!skips_require_authenticated_user(
            &Method::GET,
            "/api/v1/peers/search",
            true
        ));
    }

    #[test]
    fn limited_functional_guard_precedes_suspension_guard() {
        let mut current = current_user();
        current.user.confirmed = false;
        current.account.unavailable = true;
        assert!(matches!(
            current.require_base_callbacks(true),
            Err(AppError::Forbidden(message))
                if message == "Your login is missing a confirmed e-mail address"
        ));
        assert!(matches!(
            current.require_base_callbacks(false),
            Err(AppError::Forbidden(message)) if message == "Your login is currently disabled"
        ));
    }

    #[test]
    fn controller_scope_precedes_deferred_user_guard() {
        let mut current = current_user();
        current.user.confirmed = false;
        current.require_user_after_scope = true;
        assert!(matches!(
            current.require_scope(&["write"]),
            Err(AppError::Forbidden(message))
                if message == "This action is outside the authorized scopes"
        ));
        current.scopes.push("write".to_owned());
        assert!(matches!(
            current.require_scope(&["write"]),
            Err(AppError::Forbidden(message))
                if message == "Your login is missing a confirmed e-mail address"
        ));
    }
}
