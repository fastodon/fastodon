use crate::vendor::ruby_string::is_blank;
use chrono::{NaiveDate, NaiveDateTime};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::support::version::GemVersion;

pub const COLUMNS: &str =
    "id, release_notes, type, urgent, version, end_of_support, created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum UpdateType {
    Patch = 0,
    Minor = 1,
    Major = 2,
}

impl UpdateType {
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Patch),
            1 => Some(Self::Minor),
            2 => Some(Self::Major),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Patch => "patch",
            Self::Minor => "minor",
            Self::Major => "major",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "patch" => Some(Self::Patch),
            "minor" => Some(Self::Minor),
            "major" => Some(Self::Major),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SoftwareUpdate {
    pub id: i64,
    pub release_notes: String,
    #[sqlx(rename = "type")]
    pub kind: i32,
    pub urgent: bool,
    pub version: String,
    pub end_of_support: Option<NaiveDate>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl SoftwareUpdate {
    pub fn check_enabled(software_update_url: &str) -> bool {
        !is_blank(software_update_url)
    }

    pub fn gem_version(&self) -> GemVersion {
        GemVersion::parse(&self.version)
    }

    pub fn outdated(&self, runtime_version: &GemVersion) -> bool {
        runtime_version >= &self.gem_version()
    }

    pub fn pending(&self, runtime_version: &GemVersion) -> bool {
        self.gem_version() > *runtime_version
    }

    pub fn unsupported(&self, today: NaiveDate) -> bool {
        self.end_of_support.is_some_and(|date| date < today)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM software_updates WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn all(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM software_updates"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn urgent(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM software_updates WHERE urgent = true"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn by_version(pool: &PgPool) -> AppResult<Vec<Self>> {
        let mut updates = Self::all(pool).await?;
        updates.sort_by_key(Self::gem_version);
        Ok(updates)
    }

    pub async fn pending_to_a(
        pool: &PgPool,
        software_update_url: &str,
        runtime_version: &GemVersion,
    ) -> AppResult<Vec<Self>> {
        if !Self::check_enabled(software_update_url) {
            return Ok(Vec::new());
        }
        Ok(Self::all(pool)
            .await?
            .into_iter()
            .filter(|update| update.pending(runtime_version))
            .collect())
    }

    pub async fn any_pending(
        pool: &PgPool,
        software_update_url: &str,
        runtime_version: &GemVersion,
    ) -> AppResult<bool> {
        Ok(
            !Self::pending_to_a(pool, software_update_url, runtime_version)
                .await?
                .is_empty(),
        )
    }

    pub async fn urgent_pending(
        pool: &PgPool,
        software_update_url: &str,
        runtime_version: &GemVersion,
    ) -> AppResult<bool> {
        Ok(
            Self::pending_to_a(pool, software_update_url, runtime_version)
                .await?
                .into_iter()
                .any(|update| update.urgent),
        )
    }

    pub async fn create(
        pool: &PgPool,
        release_notes: &str,
        kind: UpdateType,
        urgent: bool,
        version: &str,
        end_of_support: Option<NaiveDate>,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO software_updates \
             (release_notes, type, urgent, version, end_of_support, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, (now() AT TIME ZONE 'UTC'), \
                     (now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
        )))
        .bind(release_notes)
        .bind(kind as i32)
        .bind(urgent)
        .bind(version)
        .bind(end_of_support)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        release_notes: &str,
        kind: UpdateType,
        urgent: bool,
        version: &str,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE software_updates SET release_notes = $2, type = $3, urgent = $4, \
             version = $5, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(release_notes)
        .bind(kind as i32)
        .bind(urgent)
        .bind(version)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM software_updates WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
