use crate::vendor::ruby_string::is_blank;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, NaiveDateTime, Utc};

use crate::app::lib::signed_request::{self, SignatureError, SignedRequest};
use crate::app::services::activitypub_fetch_remote_key_service as fetch_remote_key_service;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::keypair::{self, FromKeyid, Keypair, LegacyKeypair};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::stoplight::{ErrorTrackingPolicy, Light, RunOutcome, TrackedError};
use crate::AppState;

pub const STOPLIGHT_COOL_OFF_TIME: i64 = 5 * 60;
pub const STOPLIGHT_THRESHOLD: f64 = 1.0;

pub const HTTP_ERROR: &str = "HTTP::Error";
pub const SSL_ERROR: &str = "OpenSSL::SSL::SSLError";
pub const OTHER_ERROR: &str = "StandardError";

pub const TRACKED_ERRORS: [&str; 2] = [HTTP_ERROR, SSL_ERROR];

pub fn stoplight_wrapper(remote_ip: &str) -> Light {
    let mut light = Light::new(
        format!("source:{remote_ip}"),
        STOPLIGHT_COOL_OFF_TIME,
        STOPLIGHT_THRESHOLD,
    );
    light.error_tracking_policy = ErrorTrackingPolicy {
        tracked: TRACKED_ERRORS
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        skipped: Vec::new(),
    };
    light
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    Signature(String),
    MalformedHeader(String),
    Connection(String),
    Ssl(String),
    UnexpectedResponse,
    RedLight,
}

impl Rejection {
    pub fn message(&self) -> String {
        match self {
            Rejection::Signature(message) | Rejection::MalformedHeader(message) => message.clone(),
            Rejection::Connection(message) | Rejection::Ssl(message) => {
                format!("Failed to fetch remote data: {message}")
            }
            Rejection::UnexpectedResponse => {
                "Failed to fetch remote data (got unexpected reply from server)".to_owned()
            }
            Rejection::RedLight => {
                "Fetching attempt skipped because of recent connection failure".to_owned()
            }
        }
    }

    fn error_class(&self) -> &'static str {
        match self {
            Rejection::Connection(_) => HTTP_ERROR,
            Rejection::Ssl(_) => SSL_ERROR,
            _ => OTHER_ERROR,
        }
    }
}

fn signature_rejection(message: impl Into<String>) -> Rejection {
    Rejection::Signature(message.into())
}

fn from_request_error(error: &crate::app::lib::request::Error) -> Rejection {
    match error {
        crate::app::lib::request::Error::PrivateNetworkAddress(host) => signature_rejection(
            format!("Requests to private network addresses are disallowed (tried to query {host})"),
        ),
        crate::app::lib::request::Error::HiddenServiceBlocked => {
            signature_rejection("Instance does not support hidden service connections")
        }
        crate::app::lib::request::Error::Transport(
            crate::app::lib::request::TransportError::Tls(message),
        ) => Rejection::Ssl(message.clone()),
        other if other.is_http_error() => Rejection::Connection(other.message()),
        other => signature_rejection(other.message()),
    }
}

fn from_fetch_error(error: &crate::app::helpers::json_ld_helper::FetchError) -> Rejection {
    match error {
        crate::app::helpers::json_ld_helper::FetchError::UnexpectedResponse(_) => {
            Rejection::UnexpectedResponse
        }
        crate::app::helpers::json_ld_helper::FetchError::Request(error) => {
            from_request_error(error)
        }
    }
}

fn from_webfinger_error(error: &crate::app::lib::webfinger::FetchError) -> Rejection {
    match error {
        crate::app::lib::webfinger::FetchError::Request(error) => from_request_error(error),
        other => signature_rejection(other.message()),
    }
}

#[derive(Debug, Clone, Default)]
pub struct Verification {
    pub actor: Option<AccountRow>,
    pub failure_reason: Option<String>,
    pub failure_code: Option<u16>,
    pub key_id: Option<String>,
}

impl Verification {
    pub fn account(&self) -> Option<&AccountRow> {
        self.actor.as_ref()
    }

    pub fn code(&self) -> u16 {
        self.failure_code.unwrap_or(401)
    }

    pub fn failure_response(&self) -> Response {
        let status = StatusCode::from_u16(self.code()).unwrap_or(StatusCode::UNAUTHORIZED);
        match self.failure_reason.as_deref() {
            Some(message) => {
                crate::app::controllers::concerns::api::error_handling::json_error(status, message)
            }
            None => (status, Json(serde_json::Value::Null)).into_response(),
        }
    }
}

pub fn signed_request(env: &RequestEnv) -> bool {
    env.header("signature")
        .is_some_and(|value| !is_blank(value))
}

#[derive(Debug, Clone)]
struct ResolvedKeypair {
    uri: String,
    public_key: String,
    key_type: i32,
    revoked: bool,
    expires_at: Option<NaiveDateTime>,
    account_id: i64,
    /// `keypair.account`, when resolving the key already loaded it.
    account: Option<Box<AccountRow>>,
}

impl From<&Keypair> for ResolvedKeypair {
    fn from(keypair: &Keypair) -> Self {
        Self {
            uri: keypair.uri.clone(),
            public_key: keypair.public_key.clone(),
            key_type: keypair.key_type,
            revoked: keypair.revoked,
            expires_at: keypair.expires_at,
            account_id: keypair.account_id,
            account: None,
        }
    }
}

impl From<&LegacyKeypair> for ResolvedKeypair {
    fn from(keypair: &LegacyKeypair) -> Self {
        Self {
            uri: keypair.uri.clone(),
            public_key: keypair.public_key.clone(),
            key_type: keypair.key_type,
            revoked: false,
            expires_at: None,
            account_id: keypair.account_id,
            account: None,
        }
    }
}

impl ResolvedKeypair {
    fn legacy(keypair: &LegacyKeypair, account: AccountRow) -> Self {
        Self {
            account: Some(Box::new(account)),
            ..Self::from(keypair)
        }
    }
}

impl ResolvedKeypair {
    fn expired(&self, now: NaiveDateTime) -> bool {
        matches!(self.expires_at, Some(at) if at < now)
    }
}

struct Verifier<'a> {
    state: &'a AppState,
    env: &'a RequestEnv,
    now: DateTime<Utc>,
    failure_code: Option<u16>,
}

pub async fn verify(state: &AppState, env: &RequestEnv) -> AppResult<Verification> {
    let mut verifier = Verifier {
        state,
        env,
        now: Utc::now(),
        failure_code: None,
    };
    verifier.run().await
}

impl Verifier<'_> {
    async fn run(&mut self) -> AppResult<Verification> {
        if !signed_request(self.env) {
            return Ok(self.fail_with(signature_rejection("Request not signed"), None));
        }

        let headers = self.env.action_dispatch_headers();
        let original_fullpath = self.env.original_fullpath();
        let request = self.env.signature_request(&headers, &original_fullpath);
        let rack = self.env.rack_request();

        let signed = match SignedRequest::new(&request, &rack) {
            Ok(signed) => signed,
            Err(error) => return Ok(self.fail_with(from_signature_error(&error), None)),
        };

        let key_id = match signed.key_id() {
            Ok(value) => value.map(str::to_owned),
            Err(error) => return Ok(self.fail_with(from_signature_error(&error), None)),
        };

        match self
            .resolve_actor(&request, &rack, &signed, key_id.as_deref())
            .await?
        {
            Ok(actor) => Ok(Verification {
                actor: Some(actor),
                failure_reason: None,
                failure_code: None,
                key_id,
            }),
            Err(rejection) => Ok(self.fail_with(rejection, key_id)),
        }
    }

    fn fail_with(&mut self, rejection: Rejection, key_id: Option<String>) -> Verification {
        let code = match &rejection {
            Rejection::MalformedHeader(_) => 400,
            Rejection::Signature(_) => self.failure_code.unwrap_or(401),
            Rejection::Connection(_)
            | Rejection::Ssl(_)
            | Rejection::UnexpectedResponse
            | Rejection::RedLight => self.failure_code.unwrap_or(503),
        };
        let message = rejection.message();
        tracing::debug!("Signature verification failed: {message}");
        Verification {
            actor: None,
            failure_reason: Some(message),
            failure_code: Some(code),
            key_id,
        }
    }

    async fn resolve_actor(
        &mut self,
        request: &signed_request::SignatureRequest<'_>,
        rack: &crate::vendor::linzer::RackRequest,
        signed: &SignedRequest,
        key_id: Option<&str>,
    ) -> AppResult<Result<AccountRow, Rejection>> {
        let naive = self.now.naive_utc();
        let timestamp = self.now.timestamp();
        let name = key_id.unwrap_or_default().to_owned();

        let keypair = match self.keypair_from_key_id(key_id).await? {
            Ok(keypair) => keypair,
            Err(rejection) => return Ok(Err(rejection)),
        };

        let Some(keypair) = keypair else {
            return Ok(Err(signature_rejection(format!(
                "Public key not found for key {name}"
            ))));
        };

        if let Err(rejection) = check_keypair_validity(&keypair, &name, naive) {
            return Ok(Err(rejection));
        }

        match signed.verified(
            request,
            rack,
            &keypair.public_key,
            keypair.key_type,
            timestamp,
        ) {
            Err(error) => return Ok(Err(from_signature_error(&error))),
            Ok(true) => return Ok(Ok(self.load_actor(&keypair).await?)),
            Ok(false) => {}
        }

        let this: &Self = self;
        let remote_ip = this.env.remote_ip(&this.state.env)?;
        let refreshed = match run_stoplight(this.state, &remote_ip, this.now, || {
            this.refresh_key(&keypair)
        })
        .await?
        {
            Ok(refreshed) => refreshed,
            Err(rejection) => return Ok(Err(rejection)),
        };

        let Some(keypair) = refreshed else {
            return Ok(Err(signature_rejection(format!(
                "Could not refresh public key {name}"
            ))));
        };

        if let Err(rejection) = check_keypair_validity(&keypair, &name, naive) {
            return Ok(Err(rejection));
        }

        match signed.verified(
            request,
            rack,
            &keypair.public_key,
            keypair.key_type,
            timestamp,
        ) {
            Err(error) => Ok(Err(from_signature_error(&error))),
            Ok(true) => Ok(Ok(self.load_actor(&keypair).await?)),
            Ok(false) => {
                let actor = self.load_actor(&keypair).await?;
                Ok(Err(signature_rejection(format!(
                    "Verification failed for {} {} {}",
                    actor.to_log_human_identifier(),
                    actor.uri,
                    keypair.uri
                ))))
            }
        }
    }

    async fn load_actor(&self, keypair: &ResolvedKeypair) -> AppResult<AccountRow> {
        if let Some(account) = &keypair.account {
            return Ok(account.as_ref().clone());
        }
        crate::models::account::find_by_id(self.state.reading(), keypair.account_id)
            .await?
            .ok_or_else(|| AppError::Internal("keypair without an account".to_owned()))
    }

    async fn keypair_from_key_id(
        &mut self,
        key_id: Option<&str>,
    ) -> AppResult<Result<Option<ResolvedKeypair>, Rejection>> {
        let Some(key_id) = key_id else {
            return Ok(Ok(None));
        };

        let domain = if key_id.starts_with("acct:") {
            key_id.split('@').next_back().unwrap_or_default()
        } else {
            key_id
        };

        let not_allowed = match crate::app::helpers::domain_control_helper::domain_not_allowed_db(
            self.state.reading(),
            &self.state.runtime.config,
            domain,
        )
        .await
        {
            Ok(value) => value,
            Err(AppError::InvalidUri) => false,
            Err(error) => return Err(error),
        };

        if not_allowed {
            self.failure_code = Some(403);
            return Ok(Ok(None));
        }

        let this: &Self = self;
        let remote_ip = this.env.remote_ip(&this.state.env)?;

        if let Some(acct) = key_id.strip_prefix("acct:") {
            let acct = acct.to_owned();
            return run_stoplight(this.state, &remote_ip, this.now, || {
                this.fetch_key_from_acct(acct)
            })
            .await;
        }

        if crate::app::lib::activitypub_tag_manager::local_uri(
            Some(key_id),
            &this.state.runtime.renderer.tag_manager,
        ) {
            return Ok(Ok(None));
        }

        let stored = keypair::from_keyid(
            this.state.reading(),
            key_id,
            &this.state.runtime.renderer.ctx.uris,
            &this.state.runtime.renderer.tag_manager,
            &this.state.runtime.renderer.ctx.ostatus,
        )
        .await?;

        match stored {
            FromKeyid::Stored(keypair) => {
                return Ok(Ok(Some(ResolvedKeypair::from(keypair.as_ref()))));
            }
            FromKeyid::Legacy(keypair, account) => {
                return Ok(Ok(Some(ResolvedKeypair::legacy(&keypair, *account))));
            }
            FromKeyid::None => {}
        }

        let key_id = key_id.to_owned();
        run_stoplight(this.state, &remote_ip, this.now, || {
            this.fetch_remote_key(key_id)
        })
        .await
    }

    fn activitypub_context<'a>(
        &'a self,
        pool: &'a sqlx::PgPool,
        redis: &'a mut redis::aio::ConnectionManager,
        loader: &'a dyn crate::vendor::json_ld::context::DocumentLoader,
        date: &'a str,
    ) -> crate::app::services::activitypub_context::Context<'a> {
        self.state
            .runtime
            .context(pool, redis, loader, date, self.now)
    }

    fn storage_backend(&self) -> AppResult<crate::support::paperclip::storage::Backend> {
        Ok(self.state.runtime.storage_backend()?)
    }

    async fn fetch_remote_key(
        &self,
        key_id: String,
    ) -> AppResult<Result<Option<ResolvedKeypair>, Rejection>> {
        let date = crate::app::services::activitypub_context::http_date(self.now);
        let loader = self.state.runtime.loader(&date);
        let mut redis = self.state.redis.clone();
        let pool = self.state.writing().clone();
        let mut context = self.activitypub_context(&pool, &mut redis, &loader, &date);
        let backend = self.storage_backend()?;
        let storage = self.state.runtime.storage(&backend);

        let found = fetch_remote_key_service::call(&mut context, &storage, &key_id, false).await?;

        Ok(match found {
            Ok(fetch_remote_key_service::Found::Stored(keypair)) => {
                Ok(Some(ResolvedKeypair::from(keypair.as_ref())))
            }
            Ok(fetch_remote_key_service::Found::Legacy(keypair)) => {
                Ok(Some(ResolvedKeypair::from(keypair.as_ref())))
            }
            Ok(fetch_remote_key_service::Found::None) => Ok(None),
            Err(fetch_remote_key_service::Error::Fetch(error)) => Err(from_fetch_error(&error)),
            Err(fetch_remote_key_service::Error::Message(message)) => {
                Err(signature_rejection(message))
            }
        })
    }

    async fn fetch_key_from_acct(
        &self,
        acct: String,
    ) -> AppResult<Result<Option<ResolvedKeypair>, Rejection>> {
        let date = crate::app::services::activitypub_context::http_date(self.now);
        let loader = self.state.runtime.loader(&date);
        let mut redis = self.state.redis.clone();
        let pool = self.state.writing().clone();
        let mut context = self.activitypub_context(&pool, &mut redis, &loader, &date);
        let backend = self.storage_backend()?;
        let storage = self.state.runtime.storage(&backend);

        let resolved = crate::app::services::resolve_account_service::call(
            &mut context,
            &storage,
            acct.as_str(),
            &crate::app::services::resolve_account_service::Options {
                suppress_errors: false,
                ..Default::default()
            },
        )
        .await?;

        let account = match resolved {
            Ok(account) => account,
            Err(error) => return Ok(Err(from_webfinger_error(&error))),
        };

        let Some(account) = account else {
            return Ok(Ok(None));
        };

        let keypairs = keypair::for_account(self.state.reading(), account.id).await?;
        if let Some(keypair) = keypairs.first() {
            return Ok(Ok(Some(ResolvedKeypair::from(keypair))));
        }

        let fallback = keypair::account_key_uri(&self.state.runtime.renderer.ctx.uris, &account);
        Ok(Ok(Some(ResolvedKeypair::legacy(
            &keypair::from_legacy_account(&account, None, &fallback),
            account,
        ))))
    }

    async fn refresh_key(
        &self,
        keypair: &ResolvedKeypair,
    ) -> AppResult<Result<Option<ResolvedKeypair>, Rejection>> {
        let actor = self.load_actor(keypair).await?;

        if actor.is_local() || !actor.is_activitypub() {
            return Ok(Ok(None));
        }

        let date = crate::app::services::activitypub_context::http_date(self.now);
        let loader = self.state.runtime.loader(&date);
        let mut redis = self.state.redis.clone();
        let pool = self.state.writing().clone();
        let mut context = self.activitypub_context(&pool, &mut redis, &loader, &date);
        let backend = self.storage_backend()?;
        let storage = self.state.runtime.storage(&backend);

        let refreshed = if actor
            .decision(false)
            .is_possibly_stale(self.now.timestamp())
        {
            let acct = actor.acct();
            crate::app::services::resolve_account_service::call(
                &mut context,
                &storage,
                acct.as_str(),
                &crate::app::services::resolve_account_service::Options::default(),
            )
            .await?
            .map_err(|error| from_webfinger_error(&error))
        } else {
            crate::app::services::activitypub_fetch_remote_actor_service::call(
                &mut context,
                &storage,
                &actor.uri,
                &crate::app::services::activitypub_fetch_remote_actor_service::Options {
                    only_key: true,
                    suppress_errors: false,
                    ..Default::default()
                },
            )
            .await?
            .map_err(|error| signature_rejection(error.to_string()))
        };

        let actor = match refreshed {
            Ok(actor) => actor,
            Err(rejection) => return Ok(Err(rejection)),
        };

        let Some(actor) = actor else {
            return Ok(Ok(None));
        };

        if let Some(found) = keypair::find_by_uri(self.state.reading(), &keypair.uri).await? {
            if found.account_id == actor.id {
                return Ok(Ok(Some(ResolvedKeypair::from(&found))));
            }
        }

        if is_blank(&actor.public_key) {
            return Ok(Ok(None));
        }

        let fallback = keypair::account_key_uri(&self.state.runtime.renderer.ctx.uris, &actor);
        Ok(Ok(Some(ResolvedKeypair::legacy(
            &keypair::from_legacy_account(&actor, Some(&keypair.uri), &fallback),
            actor,
        ))))
    }
}

async fn run_stoplight<T, F, Fut>(
    state: &AppState,
    remote_ip: &str,
    now: DateTime<Utc>,
    code: F,
) -> AppResult<Result<T, Rejection>>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = AppResult<Result<T, Rejection>>>,
{
    let light = stoplight_wrapper(remote_ip);
    let mut redis = state.redis.clone();
    let (outcome, _notifications) = light
        .run(&mut redis, now, || async {
            match code().await {
                Ok(Ok(value)) => Ok(value),
                Ok(Err(rejection)) => Err(Failed::Rejected(rejection)),
                Err(error) => Err(Failed::Raised(error)),
            }
        })
        .await?;
    match outcome {
        RunOutcome::Value(value) => Ok(Ok(value)),
        RunOutcome::Blocked(_) => Ok(Err(Rejection::RedLight)),
        RunOutcome::Failed(Failed::Rejected(rejection)) => Ok(Err(rejection)),
        RunOutcome::Failed(Failed::Raised(error)) => Err(error),
    }
}

/// What the light's `code` failed with: the rejection it answers, or an error it raises.
enum Failed {
    Rejected(Rejection),
    Raised(AppError),
}

impl TrackedError for Failed {
    fn error_class(&self) -> &str {
        match self {
            Self::Rejected(rejection) => rejection.error_class(),
            Self::Raised(_) => OTHER_ERROR,
        }
    }

    fn error_message(&self) -> String {
        match self {
            Self::Rejected(rejection) => rejection.message(),
            Self::Raised(error) => error.to_string(),
        }
    }
}

fn from_signature_error(error: &SignatureError) -> Rejection {
    match error {
        SignatureError::MalformedHeader(message) => Rejection::MalformedHeader(message.clone()),
        SignatureError::Verification(message) => signature_rejection(message.clone()),
    }
}

fn check_keypair_validity(
    keypair: &ResolvedKeypair,
    key_id: &str,
    now: NaiveDateTime,
) -> Result<(), Rejection> {
    if keypair.revoked {
        return Err(signature_rejection(format!("Key {key_id} is revoked")));
    }
    if keypair.expired(now) {
        return Err(signature_rejection(format!("Key {key_id} has expired")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verifier_code(failure_code: Option<u16>, rejection: Rejection) -> u16 {
        match &rejection {
            Rejection::MalformedHeader(_) => 400,
            Rejection::Signature(_) => failure_code.unwrap_or(401),
            _ => failure_code.unwrap_or(503),
        }
    }

    #[test]
    fn a_blocked_domain_keeps_its_forbidden_code_through_the_missing_key_message() {
        assert_eq!(
            verifier_code(
                Some(403),
                signature_rejection("Public key not found for key k")
            ),
            403
        );
    }

    #[test]
    fn the_failure_code_follows_the_rejection_kind() {
        assert_eq!(verifier_code(None, signature_rejection("x")), 401);
        assert_eq!(
            verifier_code(None, Rejection::MalformedHeader("x".into())),
            400
        );
        assert_eq!(verifier_code(None, Rejection::Connection("x".into())), 503);
        assert_eq!(verifier_code(None, Rejection::UnexpectedResponse), 503);
        assert_eq!(verifier_code(None, Rejection::RedLight), 503);
    }

    #[test]
    fn a_malformed_header_overrides_an_earlier_code() {
        assert_eq!(
            verifier_code(Some(403), Rejection::MalformedHeader("bad".into())),
            400
        );
    }

    #[test]
    fn the_messages_keep_the_upstream_shape() {
        assert_eq!(
            Rejection::Connection("boom".into()).message(),
            "Failed to fetch remote data: boom"
        );
        assert_eq!(
            Rejection::UnexpectedResponse.message(),
            "Failed to fetch remote data (got unexpected reply from server)"
        );
        assert_eq!(
            Rejection::RedLight.message(),
            "Fetching attempt skipped because of recent connection failure"
        );
    }

    #[test]
    fn a_private_address_stays_a_signature_failure() {
        assert_eq!(
            from_request_error(&crate::app::lib::request::Error::PrivateNetworkAddress(
                "10.0.0.1".into()
            )),
            signature_rejection(
                "Requests to private network addresses are disallowed (tried to query 10.0.0.1)"
            )
        );
    }

    #[test]
    fn transport_failures_become_service_unavailable() {
        let error = crate::app::lib::request::Error::Transport(
            crate::app::lib::request::TransportError::ConnectFailed("refused".into()),
        );
        assert_eq!(verifier_code(None, from_request_error(&error)), 503);
        let tls = crate::app::lib::request::Error::Transport(
            crate::app::lib::request::TransportError::Tls("handshake".into()),
        );
        assert_eq!(from_request_error(&tls), Rejection::Ssl("handshake".into()));
    }

    #[test]
    fn only_the_two_upstream_errors_open_the_circuit() {
        let policy = stoplight_wrapper("198.51.100.4").error_tracking_policy;
        assert!(policy.track(HTTP_ERROR));
        assert!(policy.track(SSL_ERROR));
        assert!(!policy.track(OTHER_ERROR));
    }

    #[test]
    fn a_legacy_keypair_is_never_revoked_or_expired() {
        let keypair = ResolvedKeypair::from(&LegacyKeypair {
            account_id: 1,
            uri: "https://remote.example/users/a#main-key".to_owned(),
            public_key: "pem".to_owned(),
            key_type: keypair::TYPE_RSA,
        });
        assert!(!keypair.revoked);
        assert!(!keypair.expired(Utc::now().naive_utc()));
    }
}
