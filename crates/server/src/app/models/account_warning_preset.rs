use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, created_at, text, title, updated_at, action_category";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountWarningPreset {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub text: String,
    pub title: String,
    pub updated_at: NaiveDateTime,
    pub action_category: String,
}

/// `AccountWarningPreset::ACTIONS`: the account action types, then `all_actions`.
pub const ACTIONS: [&str; 6] = [
    "none",
    "disable",
    "sensitive",
    "silence",
    "suspend",
    "all_actions",
];

/// The column default of `action_category`.
pub const DEFAULT_ACTION_CATEGORY: &str = "all_actions";

/// The attributes `resource_params` permits.
#[derive(Debug, Clone, Copy)]
pub struct Attributes<'a> {
    pub title: &'a str,
    pub text: &'a str,
    pub action_category: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TextBlank,
    ActionCategoryInclusion,
}

pub const MODEL_NAME: &str = "account_warning_preset";

impl Error {
    pub fn attribute(self) -> &'static str {
        match self {
            Self::TextBlank => "text",
            Self::ActionCategoryInclusion => "action_category",
        }
    }
}

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::TextBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "text", "blank")
            }
            Self::ActionCategoryInclusion => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "action_category",
                    "inclusion",
                )
            }
        }
    }
}

pub enum Saved {
    Ok(AccountWarningPreset),
    Invalid(Vec<Error>),
}

/// `validates :text, presence: true` and `validates :action_category, inclusion: { in: ACTIONS }`.
pub fn validate(text: Option<&str>, action_category: &str) -> Vec<Error> {
    let mut errors = Vec::new();
    if text.is_none_or(is_blank) {
        errors.push(Error::TextBlank);
    }
    if !ACTIONS.contains(&action_category) {
        errors.push(Error::ActionCategoryInclusion);
    }
    errors
}

impl AccountWarningPreset {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_warning_presets WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    /// `AccountWarningPreset.all`: no order, as upstream asks for none.
    pub async fn all(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_warning_presets"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn alphabetic(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_warning_presets ORDER BY title ASC, text ASC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, attributes: &Attributes<'_>) -> AppResult<Saved> {
        let errors = validate(Some(attributes.text), attributes.action_category);
        if !errors.is_empty() {
            return Ok(Saved::Invalid(errors));
        }
        Ok(Saved::Ok(
            sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO account_warning_presets (text, title, action_category, created_at, updated_at) \
                 VALUES ($1, $2, $3, now(), now()) RETURNING {COLUMNS}"
            )))
            .bind(attributes.text)
            .bind(attributes.title)
            .bind(attributes.action_category)
            .fetch_one(pool)
            .await?,
        ))
    }

    pub async fn update(pool: &PgPool, id: i64, attributes: &Attributes<'_>) -> AppResult<Saved> {
        let errors = validate(Some(attributes.text), attributes.action_category);
        if !errors.is_empty() {
            return Ok(Saved::Invalid(errors));
        }
        Ok(Saved::Ok(
            sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "UPDATE account_warning_presets SET text = $2, title = $3, action_category = $4, \
                 updated_at = now() WHERE id = $1 RETURNING {COLUMNS}"
            )))
            .bind(id)
            .bind(attributes.text)
            .bind(attributes.title)
            .bind(attributes.action_category)
            .fetch_optional(pool)
            .await?
            .ok_or(AppError::NotFound)?,
        ))
    }

    pub async fn destroy(pool: &PgPool, id: i64) -> AppResult<()> {
        let deleted = sqlx::query("DELETE FROM account_warning_presets WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }
}
