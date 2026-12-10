use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, created_at, updated_at, collection_id, report_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CollectionReport {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub collection_id: i64,
    pub report_id: i64,
}

impl CollectionReport {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collection_reports WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(pool: &PgPool, collection_id: i64, report_id: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO collection_reports (collection_id, report_id, created_at, updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(collection_id)
        .bind(report_id)
        .fetch_one(pool)
        .await?)
    }
}
