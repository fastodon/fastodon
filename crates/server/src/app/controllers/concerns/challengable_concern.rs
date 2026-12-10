use chrono::{DateTime, Duration, Utc};

use crate::support::action_dispatch::session::Session;

pub const CHALLENGE_TIMEOUT: Duration = Duration::hours(1);

pub const SESSION_KEY: &str = "challenge_passed_at";

pub const OAUTH_LAYOUT: &str = "modal";
pub const DEFAULT_LAYOUT: &str = "auth";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Challenge {
    Skip,
    Passed,
    Render { invalid: bool },
}

pub fn layout(oauth: bool) -> &'static str {
    if oauth {
        OAUTH_LAYOUT
    } else {
        DEFAULT_LAYOUT
    }
}

pub fn passed_at(session: &Session) -> Option<DateTime<Utc>> {
    let raw = session.get_str(SESSION_KEY)?;
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|value| value.with_timezone(&Utc))
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f UTC")
                .ok()
                .map(|value| value.and_utc())
        })
}

pub fn passed_recently(session: &Session, now: DateTime<Utc>) -> bool {
    passed_at(session).is_some_and(|value| value >= now - CHALLENGE_TIMEOUT)
}

pub fn record_pass(session: &mut Session, now: DateTime<Utc>) {
    session.set(
        SESSION_KEY,
        serde_json::Value::String(now.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()),
    );
}

pub fn require_challenge(
    session: &mut Session,
    encrypted_password: &str,
    submitted: Option<&str>,
    password_matches: bool,
    now: DateTime<Utc>,
) -> Challenge {
    if encrypted_password.is_empty() {
        return Challenge::Skip;
    }
    if passed_recently(session, now) {
        record_pass(session, now);
        return Challenge::Passed;
    }
    match submitted {
        Some(_) if password_matches => {
            record_pass(session, now);
            Challenge::Passed
        }
        Some(_) => Challenge::Render { invalid: true },
        None => Challenge::Render { invalid: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grace_period_refreshes_and_a_wrong_password_re_renders() {
        let now = DateTime::parse_from_rfc3339("2026-08-05T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let mut session = Session::default();

        assert_eq!(
            require_challenge(&mut session, "", None, false, now),
            Challenge::Skip
        );
        assert_eq!(
            require_challenge(&mut session, "hash", None, false, now),
            Challenge::Render { invalid: false }
        );
        assert_eq!(
            require_challenge(&mut session, "hash", Some("nope"), false, now),
            Challenge::Render { invalid: true }
        );
        assert_eq!(
            require_challenge(&mut session, "hash", Some("secret"), true, now),
            Challenge::Passed
        );

        let later = now + Duration::minutes(59);
        assert_eq!(
            require_challenge(&mut session, "hash", None, false, later),
            Challenge::Passed
        );
        assert_eq!(passed_at(&session), Some(later));

        let expired = later + CHALLENGE_TIMEOUT + Duration::seconds(1);
        assert_eq!(
            require_challenge(&mut session, "hash", None, false, expired),
            Challenge::Render { invalid: false }
        );
    }
}
