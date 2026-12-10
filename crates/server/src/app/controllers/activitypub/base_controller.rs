use axum::http::header::{CONTENT_TYPE, VARY};
use axum::http::HeaderValue;
use axum::response::{IntoResponse, Response};

use crate::app::controllers::concerns::account_owned_concern::{self, Param};
use crate::app::controllers::concerns::signature_verification::{self, Verification};
use crate::app::helpers::authorized_fetch_helper;
use crate::app::lib::activitypub::tag_manager::AccountRef;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::action_controller;
use crate::AppState;

pub const CONTENT_TYPE_VALUE: &str = "application/activity+json";

pub struct Resolved {
    pub account: Option<AccountRow>,
    pub verification: Verification,
    pub authorized_fetch_mode: bool,
    /// `actors_require_signature?`.
    pub actors_require_signature: bool,
}

impl Resolved {
    pub fn public_fetch_mode(&self) -> bool {
        !self.authorized_fetch_mode
    }

    pub fn signed_request_account(&self) -> Option<&AccountRow> {
        self.verification.account()
    }

    pub fn account(&self) -> &AccountRow {
        self.account
            .as_ref()
            .expect("account required by the controller")
    }
}

pub struct Options {
    pub account_required: bool,
    /// `require_account_signature!` when `authorized_fetch_mode?`.
    pub require_account_signature: bool,
    /// `require_account_signature!` when `actors_require_signature?` (the actor itself).
    pub require_actor_signature: bool,
    pub always_require_signature: bool,
    pub skip_temporary_suspension_response: bool,
    pub skip_pending_deletion_response: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            account_required: true,
            require_account_signature: true,
            require_actor_signature: false,
            always_require_signature: false,
            skip_temporary_suspension_response: false,
            skip_pending_deletion_response: false,
        }
    }
}

pub async fn resolve(
    state: &AppState,
    env: &RequestEnv,
    param: Option<Param<'_>>,
    options: &Options,
) -> AppResult<Result<Resolved, Response>> {
    let mode = state.authorized_fetch().await?;
    let limited_federation_mode = state.runtime.config.limited_federation_mode;
    let authorized_fetch_mode =
        authorized_fetch_helper::authorized_fetch_mode(mode, limited_federation_mode);
    let actors_require_signature =
        authorized_fetch_helper::actors_require_signature(mode, limited_federation_mode);

    let account = if options.account_required {
        match param {
            Some(param) => match account_owned_concern::require_account_with_pending(
                state,
                param,
                options.skip_temporary_suspension_response,
                options.skip_pending_deletion_response,
            )
            .await?
            {
                Ok(account) => Some(account),
                Err(response) => return Ok(Err(response)),
            },
            None => return Err(crate::error::AppError::NotFound),
        }
    } else {
        None
    };

    let must_verify = options.always_require_signature
        || (options.require_account_signature && authorized_fetch_mode)
        || (options.require_actor_signature && actors_require_signature);

    let verification = if must_verify || signature_verification::signed_request(env) {
        signature_verification::verify(state, env).await?
    } else {
        Verification::default()
    };

    if must_verify && verification.account().is_none() {
        return Ok(Err(verification.failure_response()));
    }

    Ok(Ok(Resolved {
        account,
        verification,
        authorized_fetch_mode,
        actors_require_signature,
    }))
}

pub fn vary_by_signature(response: &mut Response, authorized_fetch_mode: bool) {
    let value = if authorized_fetch_mode {
        "Signature"
    } else {
        ""
    };
    response
        .headers_mut()
        .insert(VARY, HeaderValue::from_static(value));
}

pub fn render(json: &serde_json::Value) -> Response {
    render_body(crate::vendor::active_support_json::encode(json))
}

pub fn render_body(body: String) -> Response {
    ([(CONTENT_TYPE, CONTENT_TYPE_VALUE)], body).into_response()
}

pub fn expires_in(response: &mut Response, seconds: i64, public: bool) {
    action_controller::expires_in(response, seconds, public);
}

pub fn account_ref(account: &AccountRow) -> AccountRef {
    AccountRef {
        id: account.id,
        username: account.username.clone(),
        local: account.is_local(),
        instance_actor: account.is_instance_actor(),
        numeric_ap_id: account.is_numeric_ap_id(),
        uri: Some(account.uri.clone()).filter(|uri| !uri.is_empty()),
        url: account.url.clone(),
        followers_url: Some(account.followers_url.clone()).filter(|url| !url.is_empty()),
    }
}
