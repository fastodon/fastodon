use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::entity_cache::MentionAccount;
use crate::error::{AppError, AppResult};
use crate::models::custom_emoji::{self, CustomEmojiRow};
use crate::models::status::{self, StatusRow};
use crate::models::tag::TagRow;

pub const COLUMNS: &str = "id, all_day, ends_at, notification_sent_at, published, published_at, \
                           scheduled_at, starts_at, status_ids, text, created_at, updated_at";

pub const COALESCED_CHRONOLOGY_TIMESTAMPS: &str =
    "COALESCE(announcements.starts_at, announcements.scheduled_at, \
     announcements.published_at, announcements.created_at)";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Announcement {
    pub id: i64,
    pub all_day: bool,
    pub ends_at: Option<NaiveDateTime>,
    pub notification_sent_at: Option<NaiveDateTime>,
    pub published: bool,
    pub published_at: Option<NaiveDateTime>,
    pub scheduled_at: Option<NaiveDateTime>,
    pub starts_at: Option<NaiveDateTime>,
    pub status_ids: Option<Vec<i64>>,
    pub text: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attributes {
    pub text: String,
    pub scheduled_at: Option<NaiveDateTime>,
    pub starts_at: Option<NaiveDateTime>,
    pub ends_at: Option<NaiveDateTime>,
    pub all_day: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TextBlank,
    StartsAtBlank,
    EndsAtBlank,
}

pub const MODEL_NAME: &str = "announcement";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::TextBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "text", "blank")
            }
            Self::StartsAtBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "starts_at",
                "blank",
            ),
            Self::EndsAtBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "ends_at", "blank",
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    pub name: String,
    pub custom_emoji_id: Option<i64>,
    pub count: i64,
    pub me: bool,
    pub custom_emoji: Option<CustomEmojiRow>,
}

pub fn set_published(scheduled_at: Option<NaiveDateTime>, now: NaiveDateTime) -> bool {
    scheduled_at.is_none_or(|scheduled_at| scheduled_at < now)
}

pub fn validate(
    text: &str,
    starts_at: Option<NaiveDateTime>,
    ends_at: Option<NaiveDateTime>,
) -> Vec<Error> {
    let mut errors = Vec::new();

    if is_blank(text) {
        errors.push(Error::TextBlank);
    }
    if ends_at.is_some() && starts_at.is_none() {
        errors.push(Error::StartsAtBlank);
    }
    if starts_at.is_some() && ends_at.is_none() {
        errors.push(Error::EndsAtBlank);
    }

    errors
}

pub fn validation_error(errors: &[Error]) -> Option<AppError> {
    crate::app::lib::validation_error_formatter::validation_if_any(errors)
}

/// `Announcement#reactions_allowed`: `DISABLE_ANNOUNCEMENT_REACTIONS=true` turns reactions off.
pub fn reactions_allowed(env: &crate::config::env::Env) -> bool {
    crate::config::env::get(env, "DISABLE_ANNOUNCEMENT_REACTIONS") != Some("true")
}

impl Announcement {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM announcements WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_published(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM announcements WHERE published = TRUE AND id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn published_chronological(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM announcements WHERE published = TRUE \
             ORDER BY {COALESCED_CHRONOLOGY_TIMESTAMPS} ASC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn published_count(pool: &PgPool) -> AppResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM announcements WHERE published = TRUE")
                .fetch_one(pool)
                .await?,
        )
    }

    pub async fn create(
        pool: &PgPool,
        attributes: &Attributes,
        now: NaiveDateTime,
    ) -> AppResult<Self> {
        let published = set_published(attributes.scheduled_at, now);
        let published_at = if published { Some(now) } else { None };

        let errors = validate(&attributes.text, attributes.starts_at, attributes.ends_at);
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO announcements \
             (text, scheduled_at, starts_at, ends_at, all_day, published, published_at, \
              created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, (now() AT TIME ZONE 'UTC'), \
                     (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(&attributes.text)
        .bind(attributes.scheduled_at)
        .bind(attributes.starts_at)
        .bind(attributes.ends_at)
        .bind(attributes.all_day)
        .bind(published)
        .bind(published_at)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(&self, pool: &PgPool, attributes: &Attributes) -> AppResult<Self> {
        let errors = validate(&attributes.text, attributes.starts_at, attributes.ends_at);
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE announcements \
             SET text = $2, scheduled_at = $3, starts_at = $4, ends_at = $5, all_day = $6, \
                 updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(&attributes.text)
        .bind(attributes.scheduled_at)
        .bind(attributes.starts_at)
        .bind(attributes.ends_at)
        .bind(attributes.all_day)
        .fetch_one(pool)
        .await?)
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.text
    }

    pub async fn publish(&self, pool: &PgPool, now: NaiveDateTime) -> AppResult<Self> {
        let errors = validate(&self.text, self.starts_at, self.ends_at);
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE announcements \
             SET published = TRUE, published_at = $2, scheduled_at = NULL, \
                 updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(now)
        .fetch_one(pool)
        .await?)
    }

    pub async fn unpublish(&self, pool: &PgPool) -> AppResult<Self> {
        let errors = validate(&self.text, self.starts_at, self.ends_at);
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE announcements \
             SET published = FALSE, scheduled_at = NULL, \
                 updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }

    pub fn notification_sent(&self) -> bool {
        self.notification_sent_at.is_some()
    }

    pub async fn touch_notification_sent_at(
        &self,
        pool: &PgPool,
        now: NaiveDateTime,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE announcements SET notification_sent_at = $2, updated_at = $2 \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(now)
        .fetch_one(pool)
        .await?)
    }

    pub async fn write_status_ids(&self, pool: &PgPool, status_ids: &[i64]) -> AppResult<Self> {
        let errors = validate(&self.text, self.starts_at, self.ends_at);
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE announcements SET status_ids = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(status_ids)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM announcement_mutes WHERE announcement_id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM announcement_reactions WHERE announcement_id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM announcements WHERE id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn mentions(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        tag_manager: &crate::app::lib::tag_manager::TagManager,
    ) -> AppResult<Vec<MentionAccount>> {
        crate::models::account::from_text(pool, redis, &self.text, tag_manager).await
    }

    pub async fn statuses(&self, pool: &PgPool) -> AppResult<Vec<StatusRow>> {
        let Some(status_ids) = &self.status_ids else {
            return Ok(Vec::new());
        };

        Ok(sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM statuses \
             WHERE deleted_at IS NULL AND visibility IN (0, 1) AND id = ANY($1) \
             ORDER BY id DESC",
            status::COLUMNS
        )))
        .bind(status_ids)
        .fetch_all(pool)
        .await?)
    }

    pub async fn tags(&self, pool: &PgPool) -> AppResult<Vec<TagRow>> {
        let names: Vec<String> = crate::app::lib::extractor::extract_hashtags(&self.text)
            .into_iter()
            .map(|hashtag| hashtag.hashtag)
            .collect();
        TagRow::find_or_create_by_names(pool, &names).await
    }

    pub async fn tags_indexed(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Vec<TagRow>> {
        let names: Vec<String> = crate::app::lib::extractor::extract_hashtags(&self.text)
            .into_iter()
            .map(|hashtag| hashtag.hashtag)
            .collect();
        TagRow::find_or_create_by_names_indexed(pool, redis, &names).await
    }

    pub async fn emojis(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Vec<CustomEmojiRow>> {
        CustomEmojiRow::from_text(pool, redis, &self.text, None).await
    }

    pub async fn reactions(
        &self,
        pool: &PgPool,
        account_id: Option<i64>,
    ) -> AppResult<Vec<Reaction>> {
        let me = match account_id {
            None => "FALSE".to_owned(),
            Some(_) => "EXISTS( SELECT 1 FROM announcement_reactions inner_reactions \
                        WHERE inner_reactions.account_id = $2 \
                        AND inner_reactions.announcement_id = announcement_reactions.announcement_id \
                        AND inner_reactions.name = announcement_reactions.name )"
                .to_owned(),
        };

        let sql = format!(
            "SELECT announcement_reactions.name, announcement_reactions.custom_emoji_id, \
                    COUNT(*) AS count, {me} AS me \
             FROM announcement_reactions WHERE announcement_reactions.announcement_id = $1 \
             GROUP BY announcement_reactions.announcement_id, announcement_reactions.name, \
                      announcement_reactions.custom_emoji_id \
             ORDER BY MIN(announcement_reactions.created_at) ASC"
        );

        let mut query =
            sqlx::query_as::<_, (String, Option<i64>, i64, bool)>(sqlx::AssertSqlSafe(&*sql))
                .bind(self.id);
        if let Some(account_id) = account_id {
            query = query.bind(account_id);
        }
        let groups = query.fetch_all(pool).await?;

        let emoji_ids: Vec<i64> = groups
            .iter()
            .filter_map(|(_, custom_emoji_id, _, _)| *custom_emoji_id)
            .collect();
        let emojis = if emoji_ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM custom_emojis WHERE id = ANY($1)",
                custom_emoji::COLUMNS
            )))
            .bind(&emoji_ids)
            .fetch_all(pool)
            .await?
        };

        Ok(groups
            .into_iter()
            .map(|(name, custom_emoji_id, count, me)| Reaction {
                name,
                custom_emoji_id,
                count,
                me,
                custom_emoji: custom_emoji_id
                    .and_then(|id| emojis.iter().find(|emoji| emoji.id == id).cloned()),
            })
            .collect())
    }
}

pub async fn scope_for_notification(pool: &PgPool) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT users.id FROM users JOIN accounts ON accounts.id = users.account_id \
         WHERE users.confirmed_at IS NOT NULL AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
         ORDER BY users.id ASC",
    )
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(offset: i64) -> NaiveDateTime {
        chrono::DateTime::from_timestamp(1_700_000_000 + offset, 0)
            .expect("timestamp")
            .naive_utc()
    }

    #[test]
    fn a_blank_text_is_the_only_unconditional_requirement() {
        assert_eq!(validate("hello", None, None), Vec::new());
        assert_eq!(validate("", None, None), vec![Error::TextBlank]);
        assert_eq!(validate("   \n", None, None), vec![Error::TextBlank]);
    }

    #[test]
    fn each_end_of_the_window_requires_the_other() {
        assert_eq!(
            validate("hello", None, Some(at(0))),
            vec![Error::StartsAtBlank]
        );
        assert_eq!(
            validate("hello", Some(at(0)), None),
            vec![Error::EndsAtBlank]
        );
        assert_eq!(validate("hello", Some(at(0)), Some(at(60))), Vec::new());
    }

    #[test]
    fn a_blank_text_and_a_half_open_window_are_reported_together() {
        assert_eq!(
            validate("", None, Some(at(0))),
            vec![Error::TextBlank, Error::StartsAtBlank]
        );
    }

    #[test]
    fn a_missing_or_past_schedule_publishes_on_create() {
        let now = at(0);
        assert!(set_published(None, now));
        assert!(set_published(Some(at(-1)), now));
        assert!(!set_published(Some(now), now));
        assert!(!set_published(Some(at(1)), now));
    }
}
