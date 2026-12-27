use crate::app::lib::validation_error_formatter::validation_if_any;
use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

pub const CONTENT_SIZE_LIMIT: usize = 2_000;
pub const COLUMNS: &str = "id, account_id, content, created_at, report_id, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ReportNote {
    pub id: i64,
    pub account_id: i64,
    pub content: String,
    pub created_at: NaiveDateTime,
    pub report_id: i64,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportNoteChanges {
    pub account_id: Option<i64>,
    pub content: Option<String>,
    pub report_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    AccountMissing,
    ReportMissing,
    ContentBlank,
    ContentTooLong,
}

pub const MODEL_NAME: &str = "report_note";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AccountMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "account", "required",
            ),
            Self::ReportMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "report", "required",
            ),
            Self::ContentBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "content", "blank",
            ),
            Self::ContentTooLong => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "content", "too_long",
            )
            .counting(CONTENT_SIZE_LIMIT as i64),
        }
    }
}

pub fn validation_errors(
    account_exists: bool,
    report_exists: bool,
    content: Option<&str>,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if !account_exists {
        errors.push(ValidationError::AccountMissing);
    }
    if !report_exists {
        errors.push(ValidationError::ReportMissing);
    }
    if content.is_none_or(is_blank) {
        errors.push(ValidationError::ContentBlank);
    }
    if content.is_some_and(|content| content.chars().count() > CONTENT_SIZE_LIMIT) {
        errors.push(ValidationError::ContentTooLong);
    }
    errors
}

async fn validate(pool: &PgPool, account_id: i64, report_id: i64, content: &str) -> AppResult<()> {
    let (account_exists, report_exists): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=$1),\
         EXISTS(SELECT 1 FROM reports WHERE id=$2)",
    )
    .bind(account_id)
    .bind(report_id)
    .fetch_one(pool)
    .await?;
    if let Some(error) = validation_if_any(&validation_errors(
        account_exists,
        report_exists,
        Some(content),
    )) {
        Err(error)
    } else {
        Ok(())
    }
}

impl ReportNote {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(pool, "report_notes", COLUMNS, id).await
    }

    pub async fn chronological(pool: &PgPool, report_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM report_notes WHERE report_id=$1 ORDER BY id ASC"
        )))
        .bind(report_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        account_id: i64,
        report_id: i64,
        content: &str,
    ) -> AppResult<Self> {
        validate(pool, account_id, report_id, content).await?;
        let mut transaction = pool.begin().await?;
        let note = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO report_notes \
             (account_id,content,report_id,created_at,updated_at) \
             VALUES ($1,$2,$3,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(content)
        .bind(report_id)
        .fetch_one(&mut *transaction)
        .await?;
        sqlx::query("UPDATE reports SET updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1")
            .bind(report_id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        crate::models::report::Report::updated(redis, &[report_id]).await?;
        Ok(note)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        changes: ReportNoteChanges,
    ) -> AppResult<Self> {
        let account_id = changes.account_id.unwrap_or(self.account_id);
        let report_id = changes.report_id.unwrap_or(self.report_id);
        let content = changes.content.unwrap_or_else(|| self.content.clone());
        validate(pool, account_id, report_id, &content).await?;
        let mut transaction = pool.begin().await?;
        let note = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE report_notes SET account_id=$2,content=$3,report_id=$4,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(account_id)
        .bind(content)
        .bind(report_id)
        .fetch_one(&mut *transaction)
        .await?;
        let report_ids = if self.report_id == report_id {
            vec![report_id]
        } else {
            vec![self.report_id, report_id]
        };
        sqlx::query("UPDATE reports SET updated_at=(now() AT TIME ZONE 'UTC') WHERE id=ANY($1)")
            .bind(&report_ids)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        crate::models::report::Report::updated(redis, &report_ids).await?;
        Ok(note)
    }

    pub async fn destroy(
        self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM report_notes WHERE id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("UPDATE reports SET updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1")
            .bind(self.report_id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        crate::models::report::Report::updated(redis, &[self.report_id]).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_matches_presence_and_character_length() {
        assert!(validation_errors(true, true, Some("note")).is_empty());
        assert_eq!(
            validation_errors(false, false, Some(" \n")),
            [
                ValidationError::AccountMissing,
                ValidationError::ReportMissing,
                ValidationError::ContentBlank
            ]
        );
        assert!(validation_errors(true, true, Some(&"界".repeat(CONTENT_SIZE_LIMIT))).is_empty());
        assert_eq!(
            validation_errors(true, true, Some(&"界".repeat(CONTENT_SIZE_LIMIT + 1))),
            [ValidationError::ContentTooLong]
        );
    }
}
