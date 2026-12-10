use chrono::{NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str =
    "id,account_id,confirmation_token,confirmed_at,email,locale,created_at,updated_at";
pub const EMAIL_MAX_LENGTH: usize = 320;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct EmailSubscription {
    pub id: i64,
    pub account_id: i64,
    pub confirmation_token: Option<String>,
    pub confirmed_at: Option<NaiveDateTime>,
    pub email: String,
    pub locale: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub fn normalize_email(email: &str) -> String {
    crate::vendor::ruby_string::downcase(&email.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub const MODEL_NAME: &str = "email_subscription";

pub fn email_error(entry: crate::app::lib::validation_error_formatter::Entry) -> AppError {
    AppError::RecordInvalid(
        crate::app::lib::validation_error_formatter::ValidationError::record_invalid(
            MODEL_NAME,
            &[entry],
        ),
    )
}

fn email_entry(kind: &str) -> crate::app::lib::validation_error_formatter::Entry {
    crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "email", kind)
}

fn user_email_entry(kind: &str) -> crate::app::lib::validation_error_formatter::Entry {
    crate::app::lib::validation_error_formatter::Entry::new(
        crate::models::user::MODEL_NAME,
        "email",
        kind,
    )
    .on(MODEL_NAME)
}

impl EmailSubscription {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM email_subscriptions WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_confirmation_token(pool: &PgPool, token: &str) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM email_subscriptions WHERE confirmation_token=$1"
        )))
        .bind(token)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn confirmed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "confirmed_at IS NOT NULL").await
    }

    pub async fn confirmed_for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM email_subscriptions WHERE account_id=$1 AND confirmed_at IS NOT NULL ORDER BY id"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn unconfirmed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "confirmed_at IS NULL").await
    }

    async fn scope(pool: &PgPool, condition: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM email_subscriptions WHERE {condition} ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub fn is_confirmed(&self) -> bool {
        self.confirmed_at.is_some()
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        email: &str,
        locale: &str,
        skip_mx_check: bool,
        email_domain_allowlist: &str,
    ) -> AppResult<Self> {
        let email = normalize_email(email);
        Self::validate(
            pool,
            account_id,
            &email,
            skip_mx_check,
            email_domain_allowlist,
        )
        .await?;
        let confirmation_token = crate::vendor::devise::friendly_token(20);
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO email_subscriptions (account_id,confirmation_token,email,locale,created_at,updated_at) VALUES ($1,$2,$3,$4,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(confirmation_token)
        .bind(email)
        .bind(locale)
        .fetch_one(pool)
        .await?;
        row.send_confirmation_email(redis).await?;
        Ok(row)
    }

    async fn validate(
        pool: &PgPool,
        account_id: i64,
        email: &str,
        skip_mx_check: bool,
        email_domain_allowlist: &str,
    ) -> AppResult<()> {
        if email.is_empty() {
            return Err(email_error(email_entry("blank")));
        }
        if !crate::validators::email_address::is_valid(email) {
            return Err(email_error(email_entry("invalid")));
        }
        if email.chars().count() > EMAIL_MAX_LENGTH {
            return Err(email_error(
                email_entry("too_long").counting(EMAIL_MAX_LENGTH as i64),
            ));
        }
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM email_subscriptions WHERE account_id=$1 AND email=$2)",
        )
        .bind(account_id)
        .bind(email)
        .fetch_one(pool)
        .await?;
        if taken {
            return Err(email_error(email_entry("taken")));
        }
        if skip_mx_check {
            return Ok(());
        }
        let domain = crate::validators::email_mx::domain_of(email)
            .ok_or_else(|| email_error(email_entry("invalid")))?;
        if !email_domain_allowlist.is_empty() && email_domain_allowlist.contains(&domain) {
            return Ok(());
        }
        let exchanges = crate::app::lib::domain_resource::resolve_mx(&domain).await;
        let hosts = if exchanges.is_empty() {
            vec![domain.clone()]
        } else {
            exchanges.clone()
        };
        let mut reachable = false;
        for host in &hosts {
            if tokio::time::timeout(
                std::time::Duration::from_secs(5),
                tokio::net::lookup_host((host.as_str(), 0)),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .is_some_and(|mut addresses| addresses.next().is_some())
            {
                reachable = true;
                break;
            }
        }
        if !reachable {
            return Err(email_error(user_email_entry("unreachable")));
        }
        let mut domains = vec![domain];
        domains.extend(exchanges);
        if crate::models::email_domain_block::EmailDomainBlockRow::block(pool, &domains).await? {
            return Err(email_error(user_email_entry("blocked")));
        }
        Ok(())
    }

    async fn send_confirmation_email(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        crate::app::workers::mail_delivery_job::enqueue_native(
            redis,
            &crate::app::workers::mail_delivery_job::Payload::EmailSubscriptionConfirmation {
                subscription_id: self.id,
                locale: if self.locale.is_empty() {
                    "en".to_owned()
                } else {
                    self.locale.clone()
                },
            },
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn confirm(&self, pool: &PgPool) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE email_subscriptions SET confirmed_at=$2,updated_at=$2 WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(Utc::now().naive_utc())
        .fetch_one(pool)
        .await?)
    }

    pub async fn account(&self, pool: &PgPool) -> AppResult<super::account::AccountRow> {
        super::account::find(pool, self.account_id).await
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM email_subscriptions WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
