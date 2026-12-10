use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::custom_emoji::CustomEmojiRow;
use crate::models::status::MEDIA_ATTACHMENTS_LIMIT;

pub const COLUMNS: &str = "id, account_id, created_at, media_descriptions, \
                           ordered_media_attachment_ids, poll_options, quote_id, sensitive, \
                           spoiler_text, status_id, text, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StatusEdit {
    pub id: i64,
    pub account_id: Option<i64>,
    pub created_at: NaiveDateTime,
    pub media_descriptions: Option<Vec<Option<String>>>,
    pub ordered_media_attachment_ids: Option<Vec<i64>>,
    pub poll_options: Option<Vec<String>>,
    pub quote_id: Option<i64>,
    pub sensitive: Option<bool>,
    pub spoiler_text: String,
    pub status_id: i64,
    pub text: String,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreservedMediaAttachment {
    pub media_attachment_id: i64,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollSnapshot {
    pub options: Vec<String>,
    pub account_id: Option<i64>,
    pub status_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStatusEdit {
    pub status_id: i64,
    pub text: String,
    pub spoiler_text: String,
    pub sensitive: Option<bool>,
    pub ordered_media_attachment_ids: Vec<i64>,
    pub media_descriptions: Vec<Option<String>>,
    pub poll_options: Option<Vec<String>>,
    pub account_id: Option<i64>,
    pub created_at: Option<NaiveDateTime>,
    pub quote_id: Option<i64>,
    pub rate_limit: bool,
}

impl StatusEdit {
    pub fn is_reblog(&self) -> bool {
        false
    }

    pub fn with_preview_card(&self) -> bool {
        false
    }

    pub fn poll(&self) -> Option<PollSnapshot> {
        let options = self.poll_options.as_ref()?;
        if options.is_empty() {
            return None;
        }
        Some(PollSnapshot {
            options: options.clone(),
            account_id: self.account_id,
            status_id: self.status_id,
        })
    }

    pub fn with_poll(&self) -> bool {
        self.poll().is_some()
    }

    pub fn quote(&self, status_quote_id: Option<i64>) -> Option<i64> {
        match status_quote_id {
            Some(id) if Some(id) == self.quote_id => Some(id),
            _ => None,
        }
    }

    pub fn ordered_media_attachments(&self) -> Vec<PreservedMediaAttachment> {
        let Some(ids) = &self.ordered_media_attachment_ids else {
            return Vec::new();
        };
        let descriptions = self.media_descriptions.as_deref().unwrap_or(&[]);
        ids.iter()
            .take(MEDIA_ATTACHMENTS_LIMIT)
            .enumerate()
            .map(|(index, id)| PreservedMediaAttachment {
                media_attachment_id: *id,
                description: descriptions.get(index).cloned().flatten(),
            })
            .collect()
    }

    pub fn with_media(&self) -> bool {
        !self.ordered_media_attachments().is_empty()
    }

    pub fn emojifiable_text(&self) -> String {
        let mut fields = vec![self.spoiler_text.clone(), self.text.clone()];
        if let Some(poll) = self.poll() {
            fields.extend(poll.options);
        }
        fields.join(" ")
    }

    pub async fn emojis(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        status_account_domain: Option<&str>,
    ) -> AppResult<Vec<CustomEmojiRow>> {
        CustomEmojiRow::from_text(pool, redis, &self.emojifiable_text(), status_account_domain)
            .await
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_edits WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn ordered(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_edits WHERE status_id = $1 ORDER BY id ASC"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        new: NewStatusEdit,
        account_is_local: bool,
        now_epoch: i64,
    ) -> AppResult<Self> {
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO status_edits \
             (status_id, text, spoiler_text, sensitive, ordered_media_attachment_ids, \
              media_descriptions, poll_options, account_id, quote_id, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9, \
                     COALESCE($10, (now() AT TIME ZONE 'UTC')), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.status_id)
        .bind(&new.text)
        .bind(&new.spoiler_text)
        .bind(new.sensitive)
        .bind(&new.ordered_media_attachment_ids)
        .bind(&new.media_descriptions)
        .bind(new.poll_options.as_deref())
        .bind(new.account_id)
        .bind(new.quote_id)
        .bind(new.created_at)
        .fetch_one(pool)
        .await?;

        if let Some(account_id) = new.account_id {
            record_rate_limit(
                redis,
                account_id,
                account_is_local,
                new.rate_limit,
                now_epoch,
            )
            .await
            .map_err(|error| match error {
                crate::app::lib::rate_limiter::Error::RateLimitExceeded => {
                    AppError::RateLimitExceeded
                }
                crate::app::lib::rate_limiter::Error::Redis(error) => AppError::Redis(error),
            })?;
        }

        Ok(row)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Snapshot<'a> {
    pub all_media_attachment_ids: &'a [i64],
    pub descriptions: &'a std::collections::HashMap<i64, Option<String>>,
    pub poll_options: Option<&'a [String]>,
    pub account_id: Option<i64>,
    pub at_time: Option<NaiveDateTime>,
    pub quote_id: Option<i64>,
    pub rate_limit: bool,
}

pub async fn snapshot(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &crate::models::status::StatusRow,
    snapshot: &Snapshot<'_>,
    account_is_local: bool,
    now_epoch: i64,
) -> AppResult<StatusEdit> {
    let new = crate::models::status::build_snapshot(status, snapshot);
    StatusEdit::create(pool, redis, new, account_is_local, now_epoch).await
}

pub async fn record_rate_limit(
    redis: &mut ConnectionManager,
    account_id: i64,
    account_is_local: bool,
    rate_limit: bool,
    now_epoch: i64,
) -> Result<bool, crate::app::lib::rate_limiter::Error> {
    if !(rate_limit && account_is_local) {
        return Ok(false);
    }
    crate::app::lib::rate_limiter::RateLimiter::new(
        account_id,
        crate::app::lib::rate_limiter::Family::Statuses,
        now_epoch,
    )
    .record(redis, now_epoch)
    .await?;
    Ok(true)
}
