use chrono::{NaiveDate, NaiveDateTime};
use sqlx::PgPool;

use crate::error::AppResult;

pub const NONE: i32 = 0;
pub const THREE_MONTHS_WARNING: i32 = 1;
pub const TWO_WEEKS_WARNING: i32 = 2;
pub const OUT_OF_SUPPORT_WARNING: i32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SoftwareDeprecation {
    pub id: i64,
    pub branch: String,
    pub end_of_support: NaiveDate,
    pub warning_issued: i32,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl SoftwareDeprecation {
    pub fn unsupported(&self, today: NaiveDate) -> bool {
        self.end_of_support < today
    }

    pub fn current_branch(runtime_version: &str) -> String {
        runtime_version
            .split(['.', '-', '+'])
            .take(2)
            .collect::<Vec<_>>()
            .join(".")
    }

    pub async fn clear_irrelevant(pool: &PgPool, branch: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM software_deprecations WHERE branch <> $1")
            .bind(branch)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn current(pool: &PgPool, branch: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as(
            "SELECT id, branch, end_of_support, warning_issued, created_at, updated_at \
             FROM software_deprecations WHERE branch = $1",
        )
        .bind(branch)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn upsert(pool: &PgPool, branch: &str, end_of_support: NaiveDate) -> AppResult<Self> {
        Ok(sqlx::query_as(
            "INSERT INTO software_deprecations \
             (branch, end_of_support, warning_issued, created_at, updated_at) \
             VALUES ($1, $2, 0, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (branch) DO UPDATE SET end_of_support = EXCLUDED.end_of_support, \
               updated_at = (now() AT TIME ZONE 'UTC') \
             RETURNING id, branch, end_of_support, warning_issued, created_at, updated_at",
        )
        .bind(branch)
        .bind(end_of_support)
        .fetch_one(pool)
        .await?)
    }

    pub async fn mark_warning(pool: &PgPool, id: i64, warning: i32) -> AppResult<()> {
        sqlx::query(
            "UPDATE software_deprecations SET warning_issued = $2, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(id)
        .bind(warning)
        .execute(pool)
        .await?;
        Ok(())
    }
}
