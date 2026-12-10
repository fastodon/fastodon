//! `User::SignInToken`: the security code e-mailed to a password login after a long inactivity.

use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;

/// A login after this long without one is suspicious.
pub const SUSPICIOUS_INACTIVITY_DAYS: i64 = 90;
/// How long `disable!` spares the user the challenge.
pub const SIGN_IN_TOKEN_DISABLED_TTL: u64 = 96 * 60 * 60;
/// A code older than this is expired.
pub const SIGN_IN_TOKEN_VALIDITY_MINUTES: i64 = 5;
const TOKEN_LENGTH: usize = 6;

pub fn disabled_key(user_id: i64) -> String {
    format!("user.{user_id}.sign_in_token_disabled")
}

pub async fn disabled(redis: &mut ConnectionManager, user_id: i64) -> AppResult<bool> {
    Ok(redis::cmd("EXISTS")
        .arg(disabled_key(user_id))
        .query_async::<i64>(redis)
        .await?
        > 0)
}

/// `suspicious_inactive_sign_in?`. Users with two-factor authentication, or without a local
/// password (SSO, LDAP), are never challenged.
pub fn suspicious_inactive_sign_in(
    sign_in_token_disabled: bool,
    two_factor_enabled: bool,
    encrypted_password: &str,
    current_sign_in_at: Option<NaiveDateTime>,
    now: DateTime<Utc>,
) -> bool {
    !sign_in_token_disabled
        && !two_factor_enabled
        && !crate::vendor::ruby_string::is_blank(encrypted_password)
        && current_sign_in_at
            .is_some_and(|at| at < (now - Duration::days(SUSPICIOUS_INACTIVITY_DAYS)).naive_utc())
}

pub fn expired(sent_at: Option<NaiveDateTime>, now: DateTime<Utc>) -> bool {
    sent_at.is_none_or(|sent_at| {
        sent_at < (now - Duration::minutes(SIGN_IN_TOKEN_VALIDITY_MINUTES)).naive_utc()
    })
}

/// `valid_sign_in_token?`: unexpired, and equal under `Devise.secure_compare`, which refuses a
/// blank side.
pub fn valid(
    token: Option<&str>,
    sent_at: Option<NaiveDateTime>,
    attempt: &str,
    now: DateTime<Utc>,
) -> bool {
    use crate::vendor::ruby_string::is_blank;

    let Some(token) = token else {
        return false;
    };
    !expired(sent_at, now)
        && !is_blank(token)
        && !is_blank(attempt)
        && token.len() == attempt.len()
        && openssl::memcmp::eq(token.as_bytes(), attempt.as_bytes())
}

/// The user's code and when it was sent.
pub async fn find(
    pool: &PgPool,
    user_id: i64,
) -> AppResult<(Option<String>, Option<NaiveDateTime>)> {
    Ok(
        sqlx::query_as("SELECT sign_in_token,sign_in_token_sent_at FROM users WHERE id=$1")
            .bind(user_id)
            .fetch_one(pool)
            .await?,
    )
}

/// `generate_sign_in_token` then `save`: a new code sent now.
pub async fn generate(pool: &PgPool, user_id: i64, now: DateTime<Utc>) -> AppResult<()> {
    sqlx::query(
        "UPDATE users SET sign_in_token=$2,sign_in_token_sent_at=$3,updated_at=$3 WHERE id=$1",
    )
    .bind(user_id)
    .bind(crate::vendor::devise::friendly_token(TOKEN_LENGTH))
    .bind(now.naive_utc())
    .execute(pool)
    .await?;
    Ok(())
}

/// `clear_sign_in_token!`.
pub async fn clear(pool: &PgPool, user_id: i64) -> AppResult<()> {
    sqlx::query(
        "UPDATE users SET sign_in_token=NULL,sign_in_token_sent_at=NULL,updated_at=now() \
         WHERE id=$1 AND (sign_in_token IS NOT NULL OR sign_in_token_sent_at IS NOT NULL)",
    )
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// `disable_sign_in_token!`: drops the current code and spares the user the challenge for
/// `SIGN_IN_TOKEN_DISABLED_TTL`.
pub async fn disable(pool: &PgPool, redis: &mut ConnectionManager, user_id: i64) -> AppResult<()> {
    redis::cmd("SET")
        .arg(disabled_key(user_id))
        .arg("true")
        .arg("EX")
        .arg(SIGN_IN_TOKEN_DISABLED_TTL)
        .exec_async(redis)
        .await?;
    clear(pool, user_id).await
}

/// `enable_sign_in_token!`.
pub async fn enable(redis: &mut ConnectionManager, user_id: i64) -> AppResult<()> {
    redis::cmd("DEL")
        .arg(disabled_key(user_id))
        .exec_async(redis)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value).unwrap().to_utc()
    }

    #[test]
    fn only_a_long_inactive_local_password_login_is_suspicious() {
        let now = at("2026-12-07T12:00:00Z");
        // 90 days before 2026-12-07T12:00:00Z is 2026-09-08T12:00:00Z.
        let old = Some(at("2026-09-08T11:59:59Z").naive_utc());
        let recent = Some(at("2026-09-08T12:00:01Z").naive_utc());

        assert!(suspicious_inactive_sign_in(
            false, false, "$2a$hash", old, now
        ));
        assert!(!suspicious_inactive_sign_in(
            false, false, "$2a$hash", recent, now
        ));
        assert!(!suspicious_inactive_sign_in(
            false, false, "$2a$hash", None, now
        ));
        assert!(!suspicious_inactive_sign_in(
            true, false, "$2a$hash", old, now
        ));
        assert!(!suspicious_inactive_sign_in(
            false, true, "$2a$hash", old, now
        ));
        assert!(!suspicious_inactive_sign_in(false, false, "", old, now));
    }

    #[test]
    fn a_code_is_valid_for_five_minutes() {
        let now = at("2026-12-07T12:00:00Z");
        let fresh = Some(at("2026-12-07T11:55:00Z").naive_utc());
        let stale = Some(at("2026-12-07T11:54:59Z").naive_utc());

        assert!(valid(Some("abc123"), fresh, "abc123", now));
        assert!(!valid(Some("abc123"), stale, "abc123", now));
        assert!(!valid(Some("abc123"), None, "abc123", now));
        assert!(!valid(Some("abc123"), fresh, "abc124", now));
        assert!(!valid(Some("abc123"), fresh, "abc12", now));
        assert!(!valid(None, fresh, "", now));
        assert!(!valid(Some(""), fresh, "", now));
    }
}
