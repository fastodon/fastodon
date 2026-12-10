use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::custom_emoji::{self, CustomEmojiRow};
use crate::validators::reaction;

pub const COLUMNS: &str =
    "id, name, created_at, updated_at, account_id, announcement_id, custom_emoji_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AnnouncementReaction {
    pub id: i64,
    pub name: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub account_id: i64,
    pub announcement_id: i64,
    pub custom_emoji_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    UnrecognizedEmoji,
    LimitReached,
}

pub const MODEL_NAME: &str = "announcement_reaction";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::NameBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "blank")
            }
            Self::UnrecognizedEmoji => crate::app::lib::validation_error_formatter::Entry::key(
                MODEL_NAME,
                "name",
                "reactions.errors.unrecognized_emoji",
            ),
            Self::LimitReached => crate::app::lib::validation_error_formatter::Entry::base_message(
                MODEL_NAME,
                "reactions.errors.limit_reached",
            ),
        }
    }
}

pub fn validate(
    name: &str,
    custom_emoji_present: bool,
    is_new_reaction: bool,
    distinct_other_name_count: i64,
) -> Vec<Error> {
    let mut errors = Vec::new();

    if is_blank(name) {
        errors.push(Error::NameBlank);
    }

    for error in reaction::validate(
        Some(name),
        custom_emoji_present,
        is_new_reaction,
        distinct_other_name_count,
    ) {
        errors.push(match error {
            reaction::Error::UnrecognizedEmoji => Error::UnrecognizedEmoji,
            reaction::Error::LimitReached => Error::LimitReached,
        });
    }

    errors
}

pub fn validation_error(errors: &[Error]) -> Option<AppError> {
    crate::app::lib::validation_error_formatter::validation_if_any(errors)
}

pub async fn local_enabled_emoji(pool: &PgPool, name: &str) -> AppResult<Option<CustomEmojiRow>> {
    Ok(
        sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM custom_emojis \
         WHERE domain IS NULL AND disabled = FALSE AND shortcode = $1 LIMIT 1",
            custom_emoji::COLUMNS
        )))
        .bind(name)
        .fetch_optional(pool)
        .await?,
    )
}

impl AnnouncementReaction {
    pub async fn find_by_triple(
        pool: &PgPool,
        announcement_id: i64,
        account_id: i64,
        name: &str,
    ) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM announcement_reactions \
             WHERE announcement_id = $1 AND account_id = $2 AND name = $3"
        )))
        .bind(announcement_id)
        .bind(account_id)
        .bind(name)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn exists_with_name(
        pool: &PgPool,
        announcement_id: i64,
        name: &str,
    ) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM announcement_reactions \
             WHERE announcement_id = $1 AND name = $2)",
        )
        .bind(announcement_id)
        .bind(name)
        .fetch_one(pool)
        .await?)
    }

    pub async fn distinct_other_name_count(
        pool: &PgPool,
        announcement_id: i64,
        name: &str,
    ) -> AppResult<i64> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(DISTINCT name) FROM announcement_reactions \
             WHERE announcement_id = $1 AND name <> $2",
        )
        .bind(announcement_id)
        .bind(name)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        announcement_id: i64,
        account_id: i64,
        name: &str,
    ) -> AppResult<Self> {
        let custom_emoji = if is_blank(name) {
            None
        } else {
            local_enabled_emoji(pool, name).await?
        };

        let is_new_reaction = !Self::exists_with_name(pool, announcement_id, name).await?;
        let distinct_other_name_count =
            Self::distinct_other_name_count(pool, announcement_id, name).await?;

        let errors = validate(
            name,
            custom_emoji.is_some(),
            is_new_reaction,
            distinct_other_name_count,
        );
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        let record = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO announcement_reactions \
             (account_id, announcement_id, custom_emoji_id, name, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(announcement_id)
        .bind(custom_emoji.map(|emoji| emoji.id))
        .bind(name)
        .fetch_one(pool)
        .await?;

        record.queue_publish(redis).await?;

        Ok(record)
    }

    pub async fn destroy(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        announcement_destroyed: bool,
    ) -> AppResult<()> {
        sqlx::query("DELETE FROM announcement_reactions WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;

        if !announcement_destroyed {
            self.queue_publish(redis).await?;
        }

        Ok(())
    }

    async fn queue_publish(&self, redis: &mut ConnectionManager) -> AppResult<Option<String>> {
        Ok(crate::app::workers::perform_async(
            redis,
            crate::app::workers::publish_announcement_reaction(),
            vec![
                serde_json::Value::from(self.announcement_id),
                serde_json::Value::from(self.name.clone()),
            ],
        )
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_name_reports_only_the_presence_error() {
        assert_eq!(validate("", false, true, 0), vec![Error::NameBlank]);
        assert_eq!(
            validate("   ", false, true, reaction::LIMIT),
            vec![Error::NameBlank]
        );
    }

    #[test]
    fn an_unknown_shortcode_without_a_custom_emoji_is_not_an_emoji() {
        assert_eq!(
            validate("not_an_emoji", false, true, 0),
            vec![Error::UnrecognizedEmoji]
        );
        assert_eq!(validate("not_an_emoji", true, true, 0), Vec::new());
        assert_eq!(validate("😀", false, true, 0), Vec::new());
    }

    #[test]
    fn the_limit_only_stops_a_name_the_announcement_has_not_seen() {
        assert_eq!(
            validate("😀", false, true, reaction::LIMIT),
            vec![Error::LimitReached]
        );
        assert_eq!(
            validate("😀", false, false, reaction::LIMIT),
            Vec::new(),
            "an existing name is never held to the limit"
        );
        assert_eq!(validate("😀", false, true, reaction::LIMIT - 1), Vec::new());
    }

    #[test]
    fn both_a_bad_emoji_and_the_limit_can_be_reported_at_once() {
        assert_eq!(
            validate("not_an_emoji", false, true, reaction::LIMIT),
            vec![Error::UnrecognizedEmoji, Error::LimitReached]
        );
    }
}
