use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, NaiveDateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;

pub fn confirmed(confirmed_at: Option<NaiveDateTime>) -> bool {
    confirmed_at.is_some()
}

pub async fn ids(pool: &PgPool, confirmed: bool) -> AppResult<Vec<i64>> {
    let condition = if confirmed {
        "confirmed_at IS NOT NULL"
    } else {
        "confirmed_at IS NULL"
    };
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM users WHERE {condition} ORDER BY id"
    )))
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Blank,
    NotFound,
    AlreadyConfirmed,
    PeriodExpired,
}

pub const CONFIRM_WITHIN_SECONDS: i64 = 2 * 24 * 60 * 60;

fn confirm_within_in_words() -> String {
    let now = chrono::Utc::now().naive_utc();
    crate::vendor::distance_in_words::distance_of_time_in_words(
        now - chrono::Duration::seconds(CONFIRM_WITHIN_SECONDS),
        now,
        false,
        &crate::app::lib::validation_error_formatter::current_locale(),
    )
}

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        let user = crate::models::user::MODEL_NAME;
        match self {
            Self::Blank => crate::app::lib::validation_error_formatter::Entry::new(
                user,
                "confirmation_token",
                "blank",
            ),
            Self::NotFound => crate::app::lib::validation_error_formatter::Entry::new(
                user,
                "confirmation_token",
                "invalid",
            ),
            Self::AlreadyConfirmed => crate::app::lib::validation_error_formatter::Entry::new(
                user,
                "email",
                "already_confirmed",
            ),
            Self::PeriodExpired => crate::app::lib::validation_error_formatter::Entry::new(
                user,
                "email",
                "confirmation_period_expired",
            )
            .with("period", confirm_within_in_words()),
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ConfirmationState {
    pub id: i64,
    pub confirmed_at: Option<NaiveDateTime>,
    pub confirmation_token: Option<String>,
    pub confirmation_sent_at: Option<NaiveDateTime>,
    pub unconfirmed_email: Option<String>,
    pub disabled: bool,
}

const STATE_COLUMNS: &str =
    "id, confirmed_at, confirmation_token, confirmation_sent_at, unconfirmed_email, disabled";

impl ConfirmationState {
    pub fn is_confirmed(&self) -> bool {
        self.confirmed_at.is_some()
    }

    pub fn pending_reconfirmation(&self) -> bool {
        crate::vendor::devise::RECONFIRMABLE
            && self
                .unconfirmed_email
                .as_deref()
                .is_some_and(|value| !is_blank(value))
    }

    /// `User#mails_disabled?`: a user created disabled (`postpone_confirmation_emails`) gets no
    /// confirmation mail until `enable!`.
    pub fn mails_disabled(&self) -> bool {
        self.disabled && self.confirmed_at.is_none() && self.confirmation_sent_at.is_none()
    }

    pub fn pending_any_confirmation(&self) -> bool {
        !self.is_confirmed() || self.pending_reconfirmation()
    }

    pub fn period_expired(&self, now: DateTime<Utc>) -> bool {
        crate::vendor::devise::confirmation_period_expired(
            self.confirmation_sent_at.map(|at| at.and_utc().timestamp()),
            now.timestamp(),
        )
    }
}

pub async fn load(pool: &PgPool, user_id: i64) -> AppResult<Option<ConfirmationState>> {
    Ok(
        sqlx::query_as::<_, ConfirmationState>(sqlx::AssertSqlSafe(format!(
            "SELECT {STATE_COLUMNS} FROM users WHERE id = $1"
        )))
        .bind(user_id)
        .fetch_optional(pool)
        .await?,
    )
}

pub async fn generate_confirmation_token(
    pool: &PgPool,
    state: &ConfirmationState,
    now: DateTime<Utc>,
) -> AppResult<String> {
    if let Some(token) = state
        .confirmation_token
        .as_deref()
        .filter(|token| !token.is_empty())
    {
        if !state.period_expired(now) {
            return Ok(token.to_owned());
        }
    }

    let token = crate::vendor::devise::friendly_token(20);
    sqlx::query(
        "UPDATE users SET confirmation_token = $2, confirmation_sent_at = $3, updated_at = now() \
         WHERE id = $1",
    )
    .bind(state.id)
    .bind(&token)
    .bind(now.naive_utc())
    .execute(pool)
    .await?;
    Ok(token)
}

/// `User#send_confirmation_instructions`, which sends nothing while `mails_disabled?`.
pub async fn send_confirmation_instructions(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    state: &ConfirmationState,
    locale: &str,
    now: DateTime<Utc>,
) -> AppResult<Option<String>> {
    if state.mails_disabled() {
        return Ok(None);
    }
    let token = generate_confirmation_token(pool, state, now).await?;
    crate::app::workers::user_mail_delivery::enqueue(
        redis,
        state.id,
        crate::app::workers::user_mail_delivery::Action::ConfirmationInstructions {
            token: token.clone(),
        },
        locale,
        None,
    )
    .await?;
    Ok(Some(token))
}

pub async fn resend_confirmation_instructions(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
    locale: &str,
    now: DateTime<Utc>,
) -> AppResult<Result<Option<String>, Error>> {
    let Some(state) = load(pool, user_id).await? else {
        return Ok(Err(Error::NotFound));
    };
    if !state.pending_any_confirmation() {
        return Ok(Err(Error::AlreadyConfirmed));
    }
    send_confirmation_instructions(pool, redis, &state, locale, now)
        .await
        .map(Ok)
}

pub async fn find_by_confirmation_token(
    pool: &PgPool,
    secret_key_base: &str,
    token: &str,
) -> AppResult<Option<ConfirmationState>> {
    if token.is_empty() {
        return Ok(None);
    }

    let found = sqlx::query_as::<_, ConfirmationState>(sqlx::AssertSqlSafe(format!(
        "SELECT {STATE_COLUMNS} FROM users WHERE confirmation_token = $1"
    )))
    .bind(token)
    .fetch_optional(pool)
    .await?;
    if found.is_some() {
        return Ok(found);
    }

    let key = crate::vendor::devise::token_key(secret_key_base, "confirmation_token");
    let digest = crate::vendor::devise::token_digest(&key, token);
    Ok(
        sqlx::query_as::<_, ConfirmationState>(sqlx::AssertSqlSafe(format!(
            "SELECT {STATE_COLUMNS} FROM users WHERE confirmation_token = $1"
        )))
        .bind(digest)
        .fetch_optional(pool)
        .await?,
    )
}

pub async fn postpone_email_change(
    pool: &PgPool,
    state: &ConfirmationState,
    new_email: &str,
    now: DateTime<Utc>,
) -> AppResult<String> {
    let token = crate::vendor::devise::friendly_token(20);
    sqlx::query(
        "UPDATE users SET unconfirmed_email = $2, confirmation_token = $3, \
         confirmation_sent_at = $4, updated_at = now() WHERE id = $1",
    )
    .bind(state.id)
    .bind(new_email)
    .bind(&token)
    .bind(now.naive_utc())
    .execute(pool)
    .await?;
    Ok(token)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailUpdate {
    pub token: Option<String>,
    pub postponed: bool,
}

pub async fn validate_email_change(
    pool: &PgPool,
    env: &crate::config::env::Env,
    user_id: i64,
    new_email: &str,
    email_changed: bool,
    confirmed: bool,
) -> AppResult<Vec<String>> {
    let locale = crate::app::lib::validation_error_formatter::current_locale();
    let email = |kind: &str| {
        crate::app::lib::validation_error_formatter::Entry::new(
            crate::models::user::MODEL_NAME,
            "email",
            kind,
        )
    };
    let mut errors = Vec::new();

    if is_blank(new_email) {
        errors.push(email("blank").full_message(&locale));
        return Ok(errors);
    }
    if !crate::validators::email_address::is_valid(new_email) {
        errors.push(email("invalid").full_message(&locale));
    }
    if new_email.chars().count() > 320 {
        errors.push(email("too_long").counting(320).full_message(&locale));
    }

    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id <> $1 \
         AND (email = $2 OR unconfirmed_email = $2))",
    )
    .bind(user_id)
    .bind(new_email)
    .fetch_one(pool)
    .await?;
    if taken {
        errors.push(email("taken").full_message(&locale));
    }

    let apply_lists_after_confirmation =
        crate::config::env::is_true(env, "EMAIL_DOMAIN_LISTS_APPLY_AFTER_CONFIRMATION");
    if email_changed && (apply_lists_after_confirmation || !confirmed) {
        let blocked =
            crate::models::email_domain_block::EmailDomainBlockRow::block(pool, &[new_email])
                .await?;
        let canonical_blocked =
            crate::models::canonical_email_block::is_blocked(pool, new_email).await?;
        for error in crate::validators::user_email::validate(
            false,
            Some(new_email),
            blocked,
            crate::config::env::get(env, "EMAIL_DOMAIN_ALLOWLIST").unwrap_or_default(),
            crate::config::env::get(env, "EMAIL_DOMAIN_DENYLIST").unwrap_or_default(),
            canonical_blocked,
        ) {
            errors.push(
                match error {
                    crate::validators::user_email::Error::Blocked => email("blocked"),
                    crate::validators::user_email::Error::Taken => email("taken"),
                }
                .full_message(&locale),
            );
        }
    }

    Ok(errors)
}

pub struct MxContext<'a> {
    pub redis: &'a mut redis::aio::ConnectionManager,
    pub allowlist: &'a str,
    pub attempt_ip: Option<&'a str>,
    pub now: DateTime<Utc>,
}

pub async fn validate_email_mx(
    pool: &PgPool,
    new_email: &str,
    context: MxContext<'_>,
) -> AppResult<Option<String>> {
    let locale = crate::app::lib::validation_error_formatter::current_locale();
    let email = |kind: &str| {
        crate::app::lib::validation_error_formatter::Entry::new(
            crate::models::user::MODEL_NAME,
            "email",
            kind,
        )
        .full_message(&locale)
    };
    let Some(domain) = crate::validators::email_mx::domain_of(new_email) else {
        return Ok(Some(email("invalid")));
    };
    let mut domains = crate::app::lib::domain_resource::resolve_mx(&domain).await;
    let resolved = domains.len();
    domains.push(domain.clone());

    let blocked = match context.attempt_ip {
        Some(attempt_ip) => {
            crate::models::email_domain_block::EmailDomainBlockRow::block_with_history(
                pool,
                &domains,
                crate::models::email_domain_block::HistoryTick {
                    redis: context.redis,
                    attempt_ip,
                    now: context.now,
                },
            )
            .await?
        }
        None => {
            crate::models::email_domain_block::EmailDomainBlockRow::block(pool, &domains).await?
        }
    };

    Ok(
        crate::validators::email_mx::validate(
            Some(new_email),
            context.allowlist,
            resolved,
            blocked,
        )
        .map(|error| match error {
            crate::validators::email_mx::Error::Invalid => email("invalid"),
            crate::validators::email_mx::Error::Unreachable => email("unreachable"),
            crate::validators::email_mx::Error::Blocked => email("blocked"),
        }),
    )
}

pub async fn update_email(
    pool: &PgPool,
    state: &ConfirmationState,
    current_email: &str,
    new_email: &str,
    now: DateTime<Utc>,
) -> AppResult<EmailUpdate> {
    if new_email == current_email {
        return Ok(EmailUpdate {
            token: None,
            postponed: false,
        });
    }
    let token = postpone_email_change(pool, state, new_email, now).await?;
    Ok(EmailUpdate {
        token: Some(token),
        postponed: true,
    })
}

pub async fn apply_reconfirmation(
    pool: &PgPool,
    state: &ConfirmationState,
    now: DateTime<Utc>,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE users SET email = COALESCE(unconfirmed_email, email), unconfirmed_email = NULL, \
         confirmed_at = $2, updated_at = now() WHERE id = $1",
    )
    .bind(state.id)
    .bind(now.naive_utc())
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(
        confirmed_at: Option<NaiveDateTime>,
        unconfirmed_email: Option<&str>,
        sent_at: Option<NaiveDateTime>,
    ) -> ConfirmationState {
        ConfirmationState {
            id: 1,
            confirmed_at,
            confirmation_token: Some("token".to_owned()),
            confirmation_sent_at: sent_at,
            unconfirmed_email: unconfirmed_email.map(str::to_owned),
            disabled: false,
        }
    }

    #[test]
    fn a_confirmed_account_is_only_pending_while_a_new_address_waits() {
        let now = Utc::now().naive_utc();
        assert!(state(None, None, None).pending_any_confirmation());
        assert!(!state(Some(now), None, None).pending_any_confirmation());
        assert!(state(Some(now), Some("new@example.com"), None).pending_any_confirmation());
        assert!(!state(Some(now), Some("   "), None).pending_any_confirmation());
    }

    #[test]
    fn mails_wait_for_a_user_created_disabled() {
        let now = Utc::now().naive_utc();
        let disabled = |confirmed_at, sent_at| ConfirmationState {
            disabled: true,
            ..state(confirmed_at, None, sent_at)
        };
        assert!(disabled(None, None).mails_disabled());
        assert!(!disabled(None, Some(now)).mails_disabled());
        assert!(!disabled(Some(now), None).mails_disabled());
        assert!(!state(None, None, None).mails_disabled());
    }

    #[test]
    fn the_window_is_the_two_days_devise_is_configured_with() {
        let now = Utc::now();
        let fresh = now.naive_utc() - chrono::Duration::days(1);
        let stale = now.naive_utc() - chrono::Duration::days(3);
        assert!(!state(None, None, Some(fresh)).period_expired(now));
        assert!(state(None, None, Some(stale)).period_expired(now));
        assert!(!state(None, None, None).period_expired(now));
    }
}
