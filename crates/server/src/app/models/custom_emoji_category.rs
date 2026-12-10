use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, created_at, featured_emoji_id, name, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CustomEmojiCategory {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub featured_emoji_id: Option<i64>,
    pub name: Option<String>,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    NameTaken,
}

pub const MODEL_NAME: &str = "custom_emoji_category";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::NameBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "blank")
            }
            Self::NameTaken => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "taken")
            }
        }
    }
}

pub fn validate(name: Option<&str>, taken: bool) -> Vec<Error> {
    let mut errors = Vec::new();
    if name.is_none_or(is_blank) {
        errors.push(Error::NameBlank);
    }
    if taken {
        errors.push(Error::NameTaken);
    }
    errors
}

impl CustomEmojiCategory {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emoji_categories WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn alphabetic(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emoji_categories ORDER BY name ASC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, name: &str) -> AppResult<Self> {
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM custom_emoji_categories WHERE name = $1)",
        )
        .bind(name)
        .fetch_one(pool)
        .await?;
        if let Some(error) = validate(Some(name), taken).first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO custom_emoji_categories (name, created_at, updated_at) \
             VALUES ($1,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(name)
        .fetch_one(pool)
        .await?)
    }

    pub async fn find_by_name(pool: &PgPool, name: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emoji_categories WHERE name = $1"
        )))
        .bind(name)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_or_create_by_name(pool: &PgPool, name: &str) -> AppResult<Self> {
        if let Some(category) = Self::find_by_name(pool, name).await? {
            return Ok(category);
        }
        match Self::create(pool, name).await {
            Ok(category) => Ok(category),
            Err(AppError::Db(sqlx::Error::Database(error)))
                if error.constraint() == Some("index_custom_emoji_categories_on_name") =>
            {
                Self::find_by_name(pool, name)
                    .await?
                    .ok_or(AppError::NotFound)
            }
            Err(error) => Err(error),
        }
    }

    pub async fn emoji_ids(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        Ok(
            sqlx::query_scalar("SELECT id FROM custom_emojis WHERE category_id = $1 ORDER BY id")
                .bind(self.id)
                .fetch_all(pool)
                .await?,
        )
    }
}
