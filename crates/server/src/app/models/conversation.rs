use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, uri, parent_account_id, parent_status_id, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Conversation {
    pub id: i64,
    pub uri: Option<String>,
    pub parent_account_id: Option<i64>,
    pub parent_status_id: Option<i64>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub fn to_param(parent_account_id: Option<i64>, parent_status_id: Option<i64>) -> Option<String> {
    match (parent_account_id, parent_status_id) {
        (Some(account_id), Some(status_id)) => Some(format!("{account_id}-{status_id}")),
        _ => None,
    }
}

pub fn is_local(uri: Option<&str>) -> bool {
    uri.is_none()
}

pub fn is_uri_present(uri: Option<&str>) -> bool {
    uri.is_some_and(|uri| !is_blank(uri))
}

pub const OBJECT_TYPE: &str = "conversation";

pub const MODEL_NAME: &str = "conversation";

impl Conversation {
    pub fn to_param(&self) -> Option<String> {
        to_param(self.parent_account_id, self.parent_status_id)
    }

    pub fn is_local(&self) -> bool {
        is_local(self.uri.as_deref())
    }

    pub fn object_type(&self) -> &'static str {
        OBJECT_TYPE
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        Self::find_by_id(pool, id).await?.ok_or(AppError::NotFound)
    }

    pub async fn find_by_id(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM conversations WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_by_uri(pool: &PgPool, uri: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM conversations WHERE uri = $1"
        )))
        .bind(uri)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        uri: Option<&str>,
        parent_status_id: Option<i64>,
    ) -> AppResult<Self> {
        let parent_account_id = match parent_status_id {
            Some(status_id) => crate::models::status::StatusRow::find_by_id(pool, status_id)
                .await?
                .map(|status| status.account_id),
            None => None,
        };

        if is_uri_present(uri) {
            let uri = uri.unwrap_or_default();
            if Self::find_by_uri(pool, uri).await?.is_some() {
                return Err(crate::app::lib::validation_error_formatter::validation(&[
                    crate::app::lib::validation_error_formatter::Entry::new(
                        MODEL_NAME, "uri", "taken",
                    ),
                ]));
            }
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO conversations \
             (uri, parent_account_id, parent_status_id, created_at, updated_at) \
             VALUES ($1, $2, $3, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(uri)
        .bind(parent_account_id)
        .bind(parent_status_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn find_or_create_by_uri(pool: &PgPool, uri: &str) -> AppResult<Self> {
        loop {
            if let Some(existing) = Self::find_by_uri(pool, uri).await? {
                return Ok(existing);
            }
            match Self::create(pool, Some(uri), None).await {
                Ok(created) => return Ok(created),
                Err(AppError::Validation(_)) => continue,
                Err(AppError::Db(error)) if crate::error::is_unique_violation(&error) => continue,
                Err(error) => return Err(error),
            }
        }
    }

    pub async fn statuses(
        &self,
        pool: &PgPool,
    ) -> AppResult<Vec<crate::models::status::StatusRow>> {
        Ok(
            sqlx::query_as::<_, crate::models::status::StatusRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM statuses WHERE deleted_at IS NULL AND conversation_id = $1 \
                 ORDER BY id DESC",
                crate::models::status::COLUMNS
            )))
            .bind(self.id)
            .fetch_all(pool)
            .await?,
        )
    }

    pub async fn local(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM conversations WHERE uri IS NULL"
        )))
        .fetch_all(pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_param_needs_both_parents() {
        assert_eq!(to_param(Some(1), Some(2)), Some("1-2".to_owned()));
        assert_eq!(to_param(None, Some(2)), None);
        assert_eq!(to_param(Some(1), None), None);
        assert_eq!(to_param(None, None), None);
    }

    #[test]
    fn a_conversation_is_local_when_it_has_no_uri() {
        assert!(is_local(None));
        assert!(!is_local(Some("")));
        assert!(!is_local(Some("https://example.com/1")));
    }

    #[test]
    fn the_uniqueness_guard_follows_uri_question_mark_not_uri_nil() {
        assert!(!is_uri_present(None));
        assert!(!is_uri_present(Some("")));
        assert!(!is_uri_present(Some("   ")));
        assert!(is_uri_present(Some("https://example.com/1")));
    }
}
