use chrono::{Duration, NaiveDateTime};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, created_at, finished_at, imported_items, \
                           likely_mismatched, missing_status, original_filename, overwrite, \
                           processed_items, state, total_items, type, updated_at";

pub fn archive_period() -> Duration {
    Duration::weeks(1)
}

pub fn confirm_period() -> Duration {
    Duration::minutes(10)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportType {
    Following,
    Blocking,
    Muting,
    DomainBlocking,
    Bookmarks,
    Lists,
    CustomFilters,
}

impl ImportType {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Following => 0,
            Self::Blocking => 1,
            Self::Muting => 2,
            Self::DomainBlocking => 3,
            Self::Bookmarks => 4,
            Self::Lists => 5,
            Self::CustomFilters => 6,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Following),
            1 => Some(Self::Blocking),
            2 => Some(Self::Muting),
            3 => Some(Self::DomainBlocking),
            4 => Some(Self::Bookmarks),
            5 => Some(Self::Lists),
            6 => Some(Self::CustomFilters),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Following => "following",
            Self::Blocking => "blocking",
            Self::Muting => "muting",
            Self::DomainBlocking => "domain_blocking",
            Self::Bookmarks => "bookmarks",
            Self::Lists => "lists",
            Self::CustomFilters => "custom_filters",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "following" => Some(Self::Following),
            "blocking" => Some(Self::Blocking),
            "muting" => Some(Self::Muting),
            "domain_blocking" => Some(Self::DomainBlocking),
            "bookmarks" => Some(Self::Bookmarks),
            "lists" => Some(Self::Lists),
            "custom_filters" => Some(Self::CustomFilters),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unconfirmed,
    Scheduled,
    InProgress,
    Finished,
}

impl State {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Unconfirmed => 0,
            Self::Scheduled => 1,
            Self::InProgress => 2,
            Self::Finished => 3,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Unconfirmed),
            1 => Some(Self::Scheduled),
            2 => Some(Self::InProgress),
            3 => Some(Self::Finished),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Unconfirmed => "unconfirmed",
            Self::Scheduled => "scheduled",
            Self::InProgress => "in_progress",
            Self::Finished => "finished",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "unconfirmed" => Some(Self::Unconfirmed),
            "scheduled" => Some(Self::Scheduled),
            "in_progress" => Some(Self::InProgress),
            "finished" => Some(Self::Finished),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TypeBlank,
}

pub const MODEL_NAME: &str = "bulk_import";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::TypeBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "type", "blank")
            }
        }
    }
}

pub fn validate(import_type: Option<i32>) -> Vec<Error> {
    if import_type.is_none() {
        vec![Error::TypeBlank]
    } else {
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct BulkImport {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub finished_at: Option<NaiveDateTime>,
    pub imported_items: i32,
    pub likely_mismatched: bool,
    pub missing_status: bool,
    pub original_filename: String,
    pub overwrite: bool,
    pub processed_items: i32,
    pub state: i32,
    pub total_items: i32,
    pub r#type: i32,
    pub updated_at: NaiveDateTime,
}

impl BulkImport {
    pub fn import_type(&self) -> Option<ImportType> {
        ImportType::from_i32(self.r#type)
    }

    pub fn state_enum(&self) -> Option<State> {
        State::from_i32(self.state)
    }

    pub fn failure_count(&self) -> i32 {
        self.processed_items - self.imported_items
    }

    pub fn is_processing_complete(&self) -> bool {
        self.processed_items == self.total_items
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM bulk_imports WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn set_state(&self, pool: &PgPool, state: State) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE bulk_imports SET state = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(state.as_i32())
        .fetch_one(pool)
        .await?)
    }

    pub async fn progress(pool: &PgPool, bulk_import_id: i64, imported: bool) -> AppResult<Self> {
        sqlx::query("UPDATE bulk_imports SET processed_items = processed_items + 1 WHERE id = $1")
            .bind(bulk_import_id)
            .execute(pool)
            .await?;

        if imported {
            sqlx::query(
                "UPDATE bulk_imports SET imported_items = imported_items + 1 WHERE id = $1",
            )
            .bind(bulk_import_id)
            .execute(pool)
            .await?;
        }

        let bulk_import = Self::find(pool, bulk_import_id).await?;
        if !bulk_import.is_processing_complete() {
            return Ok(bulk_import);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE bulk_imports \
             SET state = $2, finished_at = (now() AT TIME ZONE 'UTC'), \
                 updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(bulk_import_id)
        .bind(State::Finished.as_i32())
        .fetch_one(pool)
        .await?)
    }
}

pub async fn archival_completed_ids(
    pool: &PgPool,
    created_at_or_before: NaiveDateTime,
) -> AppResult<Vec<i64>> {
    Ok(
        sqlx::query_scalar("SELECT id FROM bulk_imports WHERE created_at <= $1 ORDER BY id")
            .bind(created_at_or_before)
            .fetch_all(pool)
            .await?,
    )
}

pub async fn confirmation_missed_ids(
    pool: &PgPool,
    created_at_or_before: NaiveDateTime,
) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM bulk_imports WHERE state = $1 AND created_at <= $2 ORDER BY id",
    )
    .bind(State::Unconfirmed.as_i32())
    .bind(created_at_or_before)
    .fetch_all(pool)
    .await?)
}
