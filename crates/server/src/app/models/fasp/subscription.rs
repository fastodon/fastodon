use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const TYPES: [&str; 2] = ["lifecycle", "trends"];

pub const COLUMNS: &str = "id, category, created_at, fasp_provider_id, max_batch_size, \
                           subscription_type, threshold_likes, threshold_replies, \
                           threshold_shares, threshold_timeframe, updated_at";

/// `COLUMNS`, each qualified with the table, for queries that join.
fn qualified_columns() -> String {
    COLUMNS
        .split(',')
        .map(|column| format!("fasp_subscriptions.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Subscription {
    pub id: i64,
    pub category: String,
    pub created_at: NaiveDateTime,
    pub fasp_provider_id: i64,
    pub max_batch_size: i32,
    pub subscription_type: String,
    pub threshold_likes: Option<i32>,
    pub threshold_replies: Option<i32>,
    pub threshold_shares: Option<i32>,
    pub threshold_timeframe: Option<i32>,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    CategoryBlank,
    CategoryNotIncluded,
    SubscriptionTypeBlank,
    SubscriptionTypeNotIncluded,
}

pub const MODEL_NAME: &str = "fasp/subscription";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::CategoryBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "category", "blank",
            ),
            Self::CategoryNotIncluded => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "category",
                "inclusion",
            ),
            Self::SubscriptionTypeBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "subscription_type",
                "blank",
            ),
            Self::SubscriptionTypeNotIncluded => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "subscription_type",
                    "inclusion",
                )
            }
        }
    }
}

pub fn validate(category: Option<&str>, subscription_type: Option<&str>) -> Vec<Error> {
    let mut errors = Vec::new();
    if crate::vendor::ruby_string::is_nil_or_blank(category) {
        errors.push(Error::CategoryBlank);
    }
    if !category.is_some_and(|value| super::DATA_CATEGORIES.contains(&value)) {
        errors.push(Error::CategoryNotIncluded);
    }
    if crate::vendor::ruby_string::is_nil_or_blank(subscription_type) {
        errors.push(Error::SubscriptionTypeBlank);
    }
    if !subscription_type.is_some_and(|value| TYPES.contains(&value)) {
        errors.push(Error::SubscriptionTypeNotIncluded);
    }
    errors
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Threshold {
    pub timeframe: Option<i32>,
    pub shares: Option<i32>,
    pub likes: Option<i32>,
    pub replies: Option<i32>,
}

fn threshold_value(threshold: &Value, key: &str, default: i32) -> Option<i32> {
    match threshold.get(key) {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Some(default),
        Some(Value::Bool(true)) => Some(1),
        Some(Value::Number(number)) => number.as_f64().map(|value| value.trunc() as i32),
        Some(Value::String(text)) => {
            if is_blank(text) {
                None
            } else {
                Some(crate::vendor::ruby_coerce::to_i(text) as i32)
            }
        }
        Some(_) => None,
    }
}

impl Threshold {
    pub fn from_json(threshold: &Value) -> Self {
        Self {
            timeframe: threshold_value(threshold, "timeframe", 15),
            shares: threshold_value(threshold, "shares", 3),
            likes: threshold_value(threshold, "likes", 3),
            replies: threshold_value(threshold, "replies", 3),
        }
    }
}

impl Subscription {
    pub fn timeframe_start(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let timeframe = self.threshold_timeframe?;
        now.checked_sub_signed(Duration::minutes(i64::from(timeframe)))
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_subscriptions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    /// `.active.category_x.y`: `active` joins the provider's enabled `data_sharing`
    /// capabilities, so a subscription comes once for each enabled version.
    pub async fn active_category_and_type(
        pool: &PgPool,
        category: &str,
        subscription_type: &str,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM fasp_subscriptions \
             INNER JOIN fasp_providers ON fasp_providers.id = fasp_subscriptions.fasp_provider_id \
             INNER JOIN fasp_capabilities \
               ON fasp_capabilities.fasp_provider_id = fasp_providers.id \
             WHERE fasp_capabilities.name = 'data_sharing' AND fasp_capabilities.enabled = TRUE \
               AND fasp_subscriptions.category = $1 AND fasp_subscriptions.subscription_type = $2 \
             ORDER BY fasp_subscriptions.id",
            qualified_columns()
        )))
        .bind(category)
        .bind(subscription_type)
        .fetch_all(pool)
        .await?)
    }

    pub async fn find_for_provider(
        pool: &PgPool,
        fasp_provider_id: i64,
        id: i64,
    ) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_subscriptions WHERE fasp_provider_id = $1 AND id = $2"
        )))
        .bind(fasp_provider_id)
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(
        pool: &PgPool,
        fasp_provider_id: i64,
        category: &str,
        subscription_type: &str,
        max_batch_size: Option<i32>,
        threshold: Option<Threshold>,
    ) -> AppResult<Self> {
        let errors = validate(Some(category), Some(subscription_type));
        if let Some(error) = errors.first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO fasp_subscriptions \
             (fasp_provider_id, category, subscription_type, max_batch_size, threshold_timeframe, \
              threshold_shares, threshold_likes, threshold_replies, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(fasp_provider_id)
        .bind(category)
        .bind(subscription_type)
        .bind(max_batch_size)
        .bind(threshold.and_then(|threshold| threshold.timeframe))
        .bind(threshold.and_then(|threshold| threshold.shares))
        .bind(threshold.and_then(|threshold| threshold.likes))
        .bind(threshold.and_then(|threshold| threshold.replies))
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM fasp_subscriptions WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
