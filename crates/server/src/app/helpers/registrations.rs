use std::net::IpAddr;

use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::ip_block::{IpBlock, Severity};

pub fn open_registrations(mode: &str) -> bool {
    mode == "open"
}

pub fn approved_registrations(mode: &str) -> bool {
    mode == "approved"
}

pub fn closed_registrations(mode: &str) -> bool {
    mode == "none"
}

pub fn registrations_open(mode: &str) -> bool {
    mode != "none"
}

pub fn omniauth_only(omniauth_only_env: Option<&str>) -> bool {
    omniauth_only_env == Some("true")
}

pub fn allowed_registration(
    single_user_mode: bool,
    omniauth_only: bool,
    registrations_open: bool,
    invite_valid_for_use: Option<bool>,
    ip_blocked: bool,
) -> Option<bool> {
    if single_user_mode || omniauth_only {
        return Some(false);
    }
    let registration_gate = if registrations_open {
        Some(true)
    } else {
        invite_valid_for_use
    };
    registration_gate.map(|allowed| allowed && !ip_blocked)
}

pub async fn ip_blocked(pool: &PgPool, remote_ip: IpAddr) -> AppResult<bool> {
    IpBlock::exists_containing(pool, Severity::SignUpBlock, remote_ip).await
}

pub async fn allowed_registration_db(
    pool: &PgPool,
    remote_ip: IpAddr,
    single_user_mode: bool,
    omniauth_only: bool,
    registrations_open: bool,
    invite_valid_for_use: Option<bool>,
) -> AppResult<Option<bool>> {
    if single_user_mode || omniauth_only {
        return Ok(Some(false));
    }
    if !registrations_open {
        match invite_valid_for_use {
            None => return Ok(None),
            Some(false) => return Ok(Some(false)),
            Some(true) => {}
        }
    }
    Ok(Some(!ip_blocked(pool, remote_ip).await?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermsAgreementKind {
    TermsAndPrivacy,
    PrivacyOnly,
}

pub async fn live_terms_exist(pool: &PgPool) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(\
           SELECT 1 FROM terms_of_services \
           WHERE published_at IS NOT NULL \
             AND (effective_date IS NULL OR effective_date < now())\
         )",
    )
    .fetch_one(pool)
    .await?)
}

pub async fn terms_agreement_kind(pool: &PgPool) -> AppResult<TermsAgreementKind> {
    Ok(if live_terms_exist(pool).await? {
        TermsAgreementKind::TermsAndPrivacy
    } else {
        TermsAgreementKind::PrivacyOnly
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignUpMessage {
    RegistrationClosed,
    Register,
    ApplyForAccount,
    None,
}

pub fn sign_up_message(mode: &str) -> SignUpMessage {
    if closed_registrations(mode) {
        SignUpMessage::RegistrationClosed
    } else if open_registrations(mode) {
        SignUpMessage::Register
    } else if approved_registrations(mode) {
        SignUpMessage::ApplyForAccount
    } else {
        SignUpMessage::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvailableSignUpUrl {
    ExternalJoinMastodon,
    Internal,
}

pub fn available_sign_up_url(mode: &str, omniauth_only: bool) -> AvailableSignUpUrl {
    if closed_registrations(mode) || omniauth_only {
        AvailableSignUpUrl::ExternalJoinMastodon
    } else {
        AvailableSignUpUrl::Internal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_predicates() {
        assert!(open_registrations("open") && !open_registrations("none"));
        assert!(approved_registrations("approved"));
        assert!(closed_registrations("none"));
        assert!(registrations_open("open") && registrations_open("approved"));
        assert!(!registrations_open("none"));
        assert!(registrations_open("weird"));
    }

    #[test]
    fn allowed_registration_combinator() {
        assert_eq!(
            allowed_registration(false, false, true, None, false),
            Some(true)
        );
        assert_eq!(
            allowed_registration(true, false, true, None, false),
            Some(false)
        );
        assert_eq!(
            allowed_registration(false, true, true, None, false),
            Some(false)
        );
        assert_eq!(
            allowed_registration(false, false, false, Some(false), false),
            Some(false)
        );
        assert_eq!(
            allowed_registration(false, false, true, None, true),
            Some(false)
        );
        assert_eq!(
            allowed_registration(false, false, false, Some(true), false),
            Some(true)
        );
        assert_eq!(allowed_registration(false, false, false, None, false), None);
    }

    #[test]
    fn sign_up_message_and_url() {
        assert_eq!(sign_up_message("none"), SignUpMessage::RegistrationClosed);
        assert_eq!(sign_up_message("open"), SignUpMessage::Register);
        assert_eq!(sign_up_message("approved"), SignUpMessage::ApplyForAccount);
        assert_eq!(sign_up_message("weird"), SignUpMessage::None);

        assert_eq!(
            available_sign_up_url("none", false),
            AvailableSignUpUrl::ExternalJoinMastodon
        );
        assert_eq!(
            available_sign_up_url("open", true),
            AvailableSignUpUrl::ExternalJoinMastodon
        );
        assert_eq!(
            available_sign_up_url("open", false),
            AvailableSignUpUrl::Internal
        );
    }
}

/// The authorization parameters `#pre_auth_from_stored_location` takes from the stored URL.
const PRE_AUTH_PARAMS: [&str; 8] = [
    "client_id",
    "code_challenge",
    "code_challenge_method",
    "response_type",
    "response_mode",
    "redirect_uri",
    "scope",
    "state",
];

/// `RegistrationHelper#pre_auth_from_stored_location`: the OAuth authorization request saved
/// in `session[:user_return_to]`, when its client is valid and it is authorizable.
pub(crate) async fn pre_auth_from_stored_location(
    state: &crate::AppState,
    session: &crate::support::action_dispatch::session::Session,
) -> AppResult<Option<crate::app::controllers::oauth::authorizations_controller::PreAuthorization>>
{
    use crate::error::AppError;

    let Some(url) =
        crate::app::controllers::auth::sessions_controller::stored_location_for(session)
            .filter(|url| !crate::vendor::ruby_string::is_blank(url))
    else {
        return Ok(None);
    };
    let parsed = crate::vendor::addressable_uri::Uri::parse_str(&url).map_err(|error| {
        AppError::Internal(format!("Addressable::URI::InvalidURIError: {error:?}"))
    })?;
    // `query_values.with_indifferent_access` raises NoMethodError on a URL without a query.
    let values = parsed.query_values().ok_or_else(|| {
        AppError::Internal("undefined method 'with_indifferent_access' for nil".to_owned())
    })?;
    let params: std::collections::HashMap<String, String> = PRE_AUTH_PARAMS
        .iter()
        .filter_map(|key| {
            values
                .get(*key)
                .cloned()
                .flatten()
                .map(|value| ((*key).to_owned(), value))
        })
        .collect();

    match crate::app::controllers::oauth::authorizations_controller::pre_authorize(state, &params)
        .await
    {
        Ok(pre) => Ok(Some(pre)),
        Err(error) if error.status == axum::http::StatusCode::INTERNAL_SERVER_ERROR => {
            Err(AppError::Internal(error.description))
        }
        Err(_) => Ok(None),
    }
}
