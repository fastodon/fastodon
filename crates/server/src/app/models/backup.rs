use chrono::NaiveDateTime;
use indexmap::IndexMap;
use sqlx::PgPool;

use crate::config::env::{self, Env};
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::models::user::PersistedUser;
use crate::support::paperclip::attachment::{Attachment, Id};

pub const COLUMNS: &str = "id, created_at, dump_content_type, dump_file_name, dump_file_size, \
                           dump_updated_at, processed, updated_at, user_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Backup {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub dump_content_type: Option<String>,
    pub dump_file_name: Option<String>,
    pub dump_file_size: Option<i64>,
    pub dump_updated_at: Option<NaiveDateTime>,
    pub processed: bool,
    pub updated_at: NaiveDateTime,
    pub user_id: Option<i64>,
}

pub fn dump_s3_permission(env: &Env) -> Option<&'static str> {
    if env::get(env, "S3_PERMISSION") == Some("") {
        None
    } else {
        Some("private")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    UserMissing,
    DumpContentTypeInvalid,
    DumpInvalid,
}

pub const MODEL_NAME: &str = "backup";

impl Error {
    pub fn entries(self) -> Vec<crate::app::lib::validation_error_formatter::Entry> {
        use crate::app::lib::validation_error_formatter::Entry;

        match self {
            Self::UserMissing => vec![Entry::new(MODEL_NAME, "user", "required")],
            Self::DumpContentTypeInvalid => {
                vec![
                    crate::models::media_attachment::content_type_entries(MODEL_NAME, "dump")
                        .swap_remove(0),
                ]
            }
            Self::DumpInvalid => {
                let mut entries =
                    crate::models::media_attachment::content_type_entries(MODEL_NAME, "dump");
                vec![entries.swap_remove(1)]
            }
        }
    }

    pub fn message(self, locale: &str) -> String {
        self.entries()
            .iter()
            .map(|entry| entry.full_message(locale))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub fn validate(dump_content_type: Option<&str>) -> Vec<Error> {
    match dump_content_type {
        Some(content_type) if !content_type.starts_with("application") => {
            vec![Error::DumpContentTypeInvalid, Error::DumpInvalid]
        }
        _ => Vec::new(),
    }
}

pub fn validate_record(user_exists: bool, dump_content_type: Option<&str>) -> Vec<Error> {
    let mut errors = Vec::new();
    if !user_exists {
        errors.push(Error::UserMissing);
    }
    errors.extend(validate(dump_content_type));
    errors
}

fn validation_error(errors: &[Error]) -> Option<AppError> {
    if errors.is_empty() {
        None
    } else {
        Some(crate::app::lib::validation_error_formatter::validation(
            &errors
                .iter()
                .copied()
                .flat_map(Error::entries)
                .collect::<Vec<_>>(),
        ))
    }
}

impl Backup {
    pub fn dump_attachment(&self) -> Attachment {
        Attachment {
            class_name: "Backup".to_owned(),
            name: "dump".to_owned(),
            id: Id::Integer(self.id),
            to_param: Some(self.id.to_string()),
            local: None,
            storage_schema_version: 0,
            original_filename: self.dump_file_name.clone(),
            content_type: self.dump_content_type.clone(),
            updated_at: self
                .dump_updated_at
                .map(|stamp| stamp.and_utc().timestamp()),
            fingerprint: None,
            styles: IndexMap::new(),
            default_style: "original".to_owned(),
        }
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM backups WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_user(pool: &PgPool, user_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM backups WHERE user_id = $1 ORDER BY id"
        )))
        .bind(user_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, user_id: i64) -> AppResult<Self> {
        let user_exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
                .bind(user_id)
                .fetch_one(pool)
                .await?;
        if let Some(error) = validation_error(&validate_record(user_exists, None)) {
            return Err(error);
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO backups (user_id, created_at, updated_at) \
             VALUES ($1, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(user_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn user(&self, pool: &PgPool) -> AppResult<PersistedUser> {
        match self.user_id {
            Some(user_id) => PersistedUser::find(pool, user_id).await,
            None => Err(AppError::NotFound),
        }
    }

    pub async fn destroy(&self, pool: &PgPool, storage: &Storage<'_>) -> AppResult<()> {
        let deleted = sqlx::query("DELETE FROM backups WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        if deleted.rows_affected() != 0 {
            let _ = crate::support::paperclip::write::destroy(
                &self.dump_attachment(),
                storage.options,
                storage.store,
            )
            .await;
        }
        Ok(())
    }
}

impl crate::app::lib::attachment_batch::AttachedRecord for Backup {
    fn id(&self) -> i64 {
        self.id
    }

    fn attachment(&self, name: &str) -> Attachment {
        match name {
            "dump" => self.dump_attachment(),
            other => unreachable!("Backup has no attachment {other}"),
        }
    }
}
