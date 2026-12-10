use chrono::NaiveDateTime;
use serde_json::Value;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, bulk_import_id, created_at, data, updated_at";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct BulkImportRow {
    pub id: i64,
    pub bulk_import_id: i64,
    pub created_at: NaiveDateTime,
    pub data: Option<Value>,
    pub updated_at: NaiveDateTime,
}

impl BulkImportRow {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM bulk_import_rows WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_import(pool: &PgPool, bulk_import_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM bulk_import_rows WHERE bulk_import_id = $1 ORDER BY id"
        )))
        .bind(bulk_import_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM bulk_import_rows WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn create(pool: &PgPool, bulk_import_id: i64, data: &Value) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO bulk_import_rows (bulk_import_id, data, created_at, updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(bulk_import_id)
        .bind(data)
        .fetch_one(pool)
        .await?)
    }
}
