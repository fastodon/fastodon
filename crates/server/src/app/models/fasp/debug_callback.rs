use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, created_at, fasp_provider_id, ip, request_body, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct DebugCallback {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub fasp_provider_id: i64,
    pub ip: String,
    pub request_body: String,
    pub updated_at: NaiveDateTime,
}

impl DebugCallback {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_debug_callbacks WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn ordered(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_debug_callbacks ORDER BY created_at DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM fasp_debug_callbacks WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn create(
        pool: &PgPool,
        fasp_provider_id: i64,
        ip: &str,
        request_body: &str,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO fasp_debug_callbacks \
             (fasp_provider_id, ip, request_body, created_at, updated_at) \
             VALUES ($1,$2,$3,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(fasp_provider_id)
        .bind(ip)
        .bind(request_body)
        .fetch_one(pool)
        .await?)
    }
}
