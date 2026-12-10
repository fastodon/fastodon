use crate::vendor::ruby_string::is_blank;
use chrono::{Duration, NaiveDate, NaiveDateTime, Utc};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const NOTIFICATION_ACTIVITY_CUTOFF_DAYS: i64 = 365;
pub const COLUMNS: &str = "id, changelog, effective_date, notification_sent_at, published_at, \
                           text, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct TermsOfService {
    pub id: i64,
    pub changelog: String,
    pub effective_date: Option<NaiveDate>,
    pub notification_sent_at: Option<NaiveDateTime>,
    pub published_at: Option<NaiveDateTime>,
    pub text: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const MODEL_NAME: &str = "terms_of_service";

async fn validate(
    pool: &PgPool,
    id: Option<i64>,
    text: &str,
    changelog: &str,
    effective_date: Option<NaiveDate>,
    published_at: Option<NaiveDateTime>,
    today: NaiveDate,
) -> AppResult<()> {
    let mut errors = Vec::new();
    if is_blank(text) {
        errors.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME, "text", "blank",
        ));
    }
    if published_at.is_some() {
        if is_blank(changelog) {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "changelog",
                "blank",
            ));
        }
        if effective_date.is_none() {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "effective_date",
                "blank",
            ));
        }
    }
    if let Some(effective_date) = effective_date {
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM terms_of_services \
             WHERE effective_date=$1 AND ($2::bigint IS NULL OR id<>$2))",
        )
        .bind(effective_date)
        .bind(id)
        .fetch_one(pool)
        .await?;
        if taken {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "effective_date",
                "taken",
            ));
        }
        let minimum: Option<NaiveDate> = sqlx::query_scalar(
            "SELECT effective_date FROM terms_of_services \
             WHERE published_at IS NOT NULL \
             AND (effective_date IS NULL OR effective_date < (now() AT TIME ZONE 'UTC')) \
             ORDER BY coalesce(effective_date::timestamp,published_at) DESC LIMIT 1",
        )
        .fetch_optional(pool)
        .await?
        .flatten();
        let minimum = minimum.unwrap_or(today);
        if effective_date < minimum {
            errors.push(
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "effective_date",
                    "too_soon",
                )
                .with("date", minimum.to_string()),
            );
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

impl TermsOfService {
    pub fn new(text: String, effective_date: Option<NaiveDate>) -> Self {
        let now = Utc::now().naive_utc();
        Self {
            id: 0,
            changelog: String::new(),
            effective_date,
            notification_sent_at: None,
            published_at: None,
            text,
            created_at: now,
            updated_at: now,
        }
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM terms_of_services WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn published(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM terms_of_services WHERE published_at IS NOT NULL \
             ORDER BY coalesce(effective_date::timestamp,published_at) DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn live(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM terms_of_services WHERE published_at IS NOT NULL \
             AND (effective_date IS NULL OR effective_date < (now() AT TIME ZONE 'UTC')) \
             ORDER BY coalesce(effective_date::timestamp,published_at) DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn upcoming(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM terms_of_services WHERE published_at IS NOT NULL \
             AND effective_date IS NOT NULL AND effective_date > (now() AT TIME ZONE 'UTC') \
             ORDER BY effective_date ASC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn drafts(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM terms_of_services WHERE published_at IS NULL ORDER BY id DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn current(pool: &PgPool) -> AppResult<Option<Self>> {
        if let Some(row) = Self::live(pool).await?.into_iter().next() {
            return Ok(Some(row));
        }
        Ok(Self::upcoming(pool).await?.into_iter().next())
    }

    pub async fn create(
        pool: &PgPool,
        text: &str,
        changelog: &str,
        effective_date: Option<NaiveDate>,
        published_at: Option<NaiveDateTime>,
        today: NaiveDate,
    ) -> AppResult<Self> {
        validate(
            pool,
            None,
            text,
            changelog,
            effective_date,
            published_at,
            today,
        )
        .await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO terms_of_services \
             (text,changelog,effective_date,published_at,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(text)
        .bind(changelog)
        .bind(effective_date)
        .bind(published_at)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        text: &str,
        changelog: &str,
        effective_date: Option<NaiveDate>,
        published_at: Option<NaiveDateTime>,
        today: NaiveDate,
    ) -> AppResult<Self> {
        validate(
            pool,
            Some(self.id),
            text,
            changelog,
            effective_date,
            published_at,
            today,
        )
        .await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE terms_of_services SET text=$2,changelog=$3,effective_date=$4,\
             published_at=$5,updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 \
             RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(text)
        .bind(changelog)
        .bind(effective_date)
        .bind(published_at)
        .fetch_one(pool)
        .await?)
    }

    pub fn usable_effective_date(&self, today: NaiveDate) -> NaiveDate {
        self.effective_date.unwrap_or(today)
    }

    pub fn is_published(&self) -> bool {
        self.published_at.is_some()
    }

    pub fn is_effective(&self, today: NaiveDate) -> bool {
        self.is_published() && self.effective_date.is_some_and(|date| date < today)
    }

    pub async fn succeeded_by(&self, pool: &PgPool) -> AppResult<Option<Self>> {
        let Some(effective_date) = self.effective_date else {
            return Ok(None);
        };
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM terms_of_services WHERE published_at IS NOT NULL \
             AND effective_date >= $1 AND id<>$2 \
             ORDER BY coalesce(effective_date::timestamp,published_at) DESC LIMIT 1"
        )))
        .bind(effective_date)
        .bind(self.id)
        .fetch_optional(pool)
        .await?)
    }

    pub fn notification_sent(&self) -> bool {
        self.notification_sent_at.is_some()
    }

    pub async fn scope_for_interstitial(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        let published_at = self.published_at.ok_or_else(|| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "published_at",
                    "blank",
                ),
            ])
        })?;
        let cutoff = published_at - Duration::days(NOTIFICATION_ACTIVITY_CUTOFF_DAYS);
        Ok(sqlx::query_scalar(
            "SELECT users.id FROM users JOIN accounts ON accounts.id=users.account_id \
             WHERE users.confirmed_at IS NOT NULL AND users.created_at <= $1 \
             AND (accounts.suspended_at IS NOT NULL OR users.current_sign_in_at IS NULL \
             OR users.current_sign_in_at < $2) ORDER BY users.id",
        )
        .bind(published_at)
        .bind(cutoff)
        .fetch_all(pool)
        .await?)
    }

    pub async fn scope_for_notification(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        let published_at = self.published_at.ok_or_else(|| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "published_at",
                    "blank",
                ),
            ])
        })?;
        let cutoff = published_at - Duration::days(NOTIFICATION_ACTIVITY_CUTOFF_DAYS);
        Ok(sqlx::query_scalar(
            "SELECT users.id FROM users JOIN accounts ON accounts.id=users.account_id \
             WHERE users.confirmed_at IS NOT NULL AND users.created_at <= $1 \
             AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL AND users.current_sign_in_at >= $2 \
             ORDER BY users.id",
        )
        .bind(published_at)
        .bind(cutoff)
        .fetch_all(pool)
        .await?)
    }

    pub async fn mark_notification_sent(&self, pool: &PgPool) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE terms_of_services SET notification_sent_at=(now() AT TIME ZONE 'UTC'),\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM terms_of_services WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

pub fn today_utc() -> NaiveDate {
    Utc::now().date_naive()
}
