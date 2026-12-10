use crate::support::action_dispatch::session::Session;

pub const ATTEMPT_USER_ID: &str = "attempt_user_id";
pub const ATTEMPT_USER_UPDATED_AT: &str = "attempt_user_updated_at";
pub const WEBAUTHN_CHALLENGE: &str = "webauthn_challenge";

pub const MAX_2FA_ATTEMPTS_PER_HOUR: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemeType {
    Webauthn,
    Totp,
}

impl SchemeType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Webauthn => "webauthn",
            Self::Totp => "totp",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    PasswordOnly,
    PromptForTwoFactor(SchemeType),
    Webauthn,
    Otp,
    RestartSession,
    Nothing,
}

pub fn scheme_type(webauthn_enabled: bool, otp_attempt_present: bool) -> SchemeType {
    if webauthn_enabled && !otp_attempt_present {
        SchemeType::Webauthn
    } else {
        SchemeType::Totp
    }
}

pub fn register_attempt_in_session(session: &mut Session, user_id: i64, updated_at: &str) {
    session.set(ATTEMPT_USER_ID, serde_json::Value::from(user_id));
    session.set(
        ATTEMPT_USER_UPDATED_AT,
        serde_json::Value::String(updated_at.to_owned()),
    );
}

pub fn clear_attempt_from_session(session: &mut Session) {
    session.delete(ATTEMPT_USER_ID);
    session.delete(ATTEMPT_USER_UPDATED_AT);
}

pub fn attempt_user_id(session: &Session) -> Option<i64> {
    session
        .get(ATTEMPT_USER_ID)
        .and_then(serde_json::Value::as_i64)
}

pub fn attempt_user_updated_at(session: &Session) -> Option<&str> {
    session.get_str(ATTEMPT_USER_UPDATED_AT)
}

pub struct Attempt<'a> {
    pub email_present: bool,
    pub password_valid: bool,
    pub webauthn_enabled: bool,
    pub credential_present: bool,
    pub otp_attempt_present: bool,
    pub stored_updated_at: Option<&'a str>,
    pub user_updated_at: &'a str,
}

pub fn authenticate_with_two_factor(session: &Session, attempt: &Attempt<'_>) -> Step {
    if attempt.email_present {
        return if attempt.password_valid {
            Step::PromptForTwoFactor(scheme_type(
                attempt.webauthn_enabled,
                attempt.otp_attempt_present,
            ))
        } else {
            Step::PasswordOnly
        };
    }

    if attempt_user_id(session).is_none() {
        return Step::Nothing;
    }

    if attempt.stored_updated_at != Some(attempt.user_updated_at) {
        return Step::RestartSession;
    }

    if attempt.webauthn_enabled && attempt.credential_present {
        return Step::Webauthn;
    }

    if attempt.otp_attempt_present {
        return Step::Otp;
    }

    Step::Nothing
}

pub fn second_factor_attempts_key(user_id: i64, hour: u32) -> String {
    format!("2fa_auth_attempts:{user_id}:{hour}")
}

pub fn failure_notification_key(user_id: i64) -> String {
    format!("2fa_failure_notification:{user_id}")
}

pub fn rate_limited(attempts: i64) -> bool {
    attempts >= MAX_2FA_ATTEMPTS_PER_HOUR
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt<'a>(stored: Option<&'a str>) -> Attempt<'a> {
        Attempt {
            email_present: false,
            password_valid: false,
            webauthn_enabled: false,
            credential_present: false,
            otp_attempt_present: false,
            stored_updated_at: stored,
            user_updated_at: "2026-08-05 12:00:00 UTC",
        }
    }

    #[test]
    fn the_second_factor_branch_follows_the_session_and_params() {
        let mut session = Session::default();

        assert_eq!(
            authenticate_with_two_factor(
                &session,
                &Attempt {
                    email_present: true,
                    password_valid: true,
                    webauthn_enabled: true,
                    ..attempt(None)
                }
            ),
            Step::PromptForTwoFactor(SchemeType::Webauthn)
        );
        assert_eq!(
            authenticate_with_two_factor(
                &session,
                &Attempt {
                    email_present: true,
                    password_valid: true,
                    webauthn_enabled: true,
                    otp_attempt_present: true,
                    ..attempt(None)
                }
            ),
            Step::PromptForTwoFactor(SchemeType::Totp)
        );
        assert_eq!(
            authenticate_with_two_factor(
                &session,
                &Attempt {
                    email_present: true,
                    ..attempt(None)
                }
            ),
            Step::PasswordOnly
        );

        assert_eq!(
            authenticate_with_two_factor(&session, &attempt(None)),
            Step::Nothing
        );

        register_attempt_in_session(&mut session, 7, "2026-08-05 12:00:00 UTC");
        assert_eq!(attempt_user_id(&session), Some(7));

        assert_eq!(
            authenticate_with_two_factor(&session, &attempt(Some("stale"))),
            Step::RestartSession
        );
        assert_eq!(
            authenticate_with_two_factor(
                &session,
                &Attempt {
                    webauthn_enabled: true,
                    credential_present: true,
                    ..attempt(Some("2026-08-05 12:00:00 UTC"))
                }
            ),
            Step::Webauthn
        );
        assert_eq!(
            authenticate_with_two_factor(
                &session,
                &Attempt {
                    otp_attempt_present: true,
                    ..attempt(Some("2026-08-05 12:00:00 UTC"))
                }
            ),
            Step::Otp
        );

        clear_attempt_from_session(&mut session);
        assert_eq!(attempt_user_id(&session), None);
        assert!(rate_limited(MAX_2FA_ATTEMPTS_PER_HOUR));
        assert!(!rate_limited(MAX_2FA_ATTEMPTS_PER_HOUR - 1));
        assert_eq!(second_factor_attempts_key(7, 13), "2fa_auth_attempts:7:13");
        assert_eq!(failure_notification_key(7), "2fa_failure_notification:7");
    }
}
