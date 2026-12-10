use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, category, created_at, cursor, fasp_provider_id, fulfilled, \
                           max_count, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct BackfillRequest {
    pub id: i64,
    pub category: String,
    pub created_at: NaiveDateTime,
    pub cursor: Option<String>,
    pub fasp_provider_id: i64,
    pub fulfilled: bool,
    pub max_count: i32,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    CategoryBlank,
    CategoryNotIncluded,
    MaxCountBlank,
    MaxCountNotANumber,
}

pub const MODEL_NAME: &str = "fasp/backfill_request";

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
            Self::MaxCountBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "max_count",
                "blank",
            ),
            Self::MaxCountNotANumber => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "max_count",
                "not_a_number",
            ),
        }
    }
}

pub fn validate(category: Option<&str>, max_count: Option<i32>) -> Vec<Error> {
    let mut errors = Vec::new();
    if crate::vendor::ruby_string::is_nil_or_blank(category) {
        errors.push(Error::CategoryBlank);
    }
    if !category.is_some_and(|value| super::DATA_CATEGORIES.contains(&value)) {
        errors.push(Error::CategoryNotIncluded);
    }
    if max_count.is_none() {
        errors.push(Error::MaxCountBlank);
        errors.push(Error::MaxCountNotANumber);
    }
    errors
}

impl BackfillRequest {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_backfill_requests WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_for_provider(
        pool: &PgPool,
        fasp_provider_id: i64,
        id: i64,
    ) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_backfill_requests \
             WHERE fasp_provider_id = $1 AND id = $2"
        )))
        .bind(fasp_provider_id)
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    fn base_scope_sql(&self, bound: bool) -> Option<String> {
        let cursor_clause = if bound { " AND accounts.id < $2" } else { "" };
        match self.category.as_str() {
            "account" => Some(format!(
                "SELECT accounts.id FROM accounts \
                 LEFT JOIN users ON users.account_id = accounts.id \
                 INNER JOIN account_stats ON account_stats.account_id = accounts.id \
                 WHERE accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL AND accounts.silenced_at IS NULL \
                   AND accounts.moved_to_account_id IS NULL AND accounts.discoverable = TRUE \
                   AND (accounts.domain IS NOT NULL OR \
                        (users.approved = TRUE AND users.confirmed_at IS NOT NULL)) \
                   AND accounts.id <> {}{cursor_clause} \
                 ORDER BY accounts.id DESC LIMIT $1",
                crate::models::account::INSTANCE_ACTOR_ID
            )),
            "content" => Some(format!(
                "SELECT statuses.id FROM statuses \
                 INNER JOIN accounts ON accounts.id = statuses.account_id \
                 WHERE statuses.deleted_at IS NULL AND statuses.reblog_of_id IS NULL \
                   AND statuses.visibility = 0 AND accounts.indexable = TRUE{} \
                 ORDER BY statuses.id DESC LIMIT $1",
                if bound { " AND statuses.id < $2" } else { "" }
            )),
            _ => None,
        }
    }

    pub async fn next_ids(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        let cursor = self
            .cursor
            .as_deref()
            .filter(|value| !is_blank(value))
            .map(crate::vendor::ruby_coerce::to_i);
        let Some(sql) = self.base_scope_sql(cursor.is_some()) else {
            return Ok(Vec::new());
        };
        let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(&*sql))
            .bind(i64::from(self.max_count));
        if let Some(cursor) = cursor {
            query = query.bind(cursor);
        }
        Ok(query.fetch_all(pool).await?)
    }

    pub async fn next_uris(
        &self,
        pool: &PgPool,
        uris: &crate::app::lib::activitypub::tag_manager::Uris,
    ) -> AppResult<Vec<Option<String>>> {
        let ids = self.next_ids(pool).await?;
        let mut result = Vec::with_capacity(ids.len());
        match self.category.as_str() {
            "account" => {
                for row in crate::models::account::find_many(pool, &ids).await? {
                    result.push(uris.uri_for(
                        &crate::app::lib::activitypub::tag_manager::Target::Account(
                            crate::app::lib::inline_renderer::account_ref(&row),
                        ),
                    ));
                }
            }
            "content" => {
                let rows = crate::models::status::StatusRow::find_many(pool, &ids).await?;
                let author_ids: Vec<i64> = rows.iter().map(|row| row.account_id).collect();
                let authors = crate::models::account::find_many(pool, &author_ids).await?;
                for (row, author) in rows.iter().zip(&authors) {
                    result.push(uris.uri_for(
                        &crate::app::lib::activitypub::tag_manager::Target::Status(
                            crate::app::lib::inline_renderer::status_ref(row, author, None),
                        ),
                    ));
                }
            }
            _ => {}
        }
        Ok(result)
    }

    pub async fn more_objects_available(&self, pool: &PgPool, next_ids: &[i64]) -> AppResult<bool> {
        let Some(last) = next_ids.last().copied() else {
            return Ok(false);
        };
        let Some(sql) = self.base_scope_sql(true) else {
            return Ok(false);
        };
        Ok(!sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(&*sql))
            .bind(i64::from(self.max_count))
            .bind(last)
            .fetch_all(pool)
            .await?
            .is_empty())
    }

    pub async fn advance(&self, pool: &PgPool) -> AppResult<Self> {
        let next_ids = self.next_ids(pool).await?;
        if self.more_objects_available(pool, &next_ids).await? {
            let cursor = next_ids.last().copied().map(|id| id.to_string());
            Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "UPDATE fasp_backfill_requests \
                 SET cursor = $2, updated_at = (now() AT TIME ZONE 'UTC') \
                 WHERE id = $1 RETURNING {COLUMNS}"
            )))
            .bind(self.id)
            .bind(cursor)
            .fetch_one(pool)
            .await?)
        } else {
            Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "UPDATE fasp_backfill_requests \
                 SET fulfilled = TRUE, updated_at = (now() AT TIME ZONE 'UTC') \
                 WHERE id = $1 RETURNING {COLUMNS}"
            )))
            .bind(self.id)
            .fetch_one(pool)
            .await?)
        }
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        fasp_provider_id: i64,
        category: &str,
        max_count: i32,
    ) -> AppResult<Self> {
        let errors = validate(Some(category), Some(max_count));
        if let Some(error) = errors.first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO fasp_backfill_requests \
             (fasp_provider_id, category, max_count, created_at, updated_at) \
             VALUES ($1,$2,$3,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(fasp_provider_id)
        .bind(category)
        .bind(max_count)
        .fetch_one(pool)
        .await?;
        row.queue_fulfillment_job(redis).await?;
        Ok(row)
    }

    pub async fn queue_fulfillment_job(
        &self,
        redis: &mut ConnectionManager,
    ) -> Result<Option<String>, redis::RedisError> {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::fasp_backfill(),
            vec![serde_json::Value::from(self.id)],
        )
        .await
    }
}
