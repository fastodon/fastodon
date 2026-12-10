use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, allowed, language, rank, score, status_id";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct StatusTrend {
    pub id: i64,
    pub account_id: i64,
    pub allowed: bool,
    pub language: Option<String>,
    pub rank: i32,
    pub score: f64,
    pub status_id: i64,
}

impl StatusTrend {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_trends WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_status(pool: &PgPool, status_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_trends WHERE status_id=$1"
        )))
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        status_id: i64,
        account_id: i64,
        allowed: bool,
        language: Option<&str>,
        rank: i32,
        score: f64,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO status_trends (status_id,account_id,allowed,language,rank,score) \
             VALUES ($1,$2,$3,$4,$5,$6) RETURNING {COLUMNS}"
        )))
        .bind(status_id)
        .bind(account_id)
        .bind(allowed)
        .bind(language)
        .bind(rank)
        .bind(score)
        .fetch_one(pool)
        .await?)
    }

    pub async fn allowed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(
            "SELECT status_trends.id,status_trends.account_id,status_trends.allowed,\
             status_trends.language,status_trends.rank,status_trends.score,status_trends.status_id \
             FROM status_trends \
             INNER JOIN (SELECT account_id,MAX(score) AS max_score FROM status_trends \
             GROUP BY account_id) grouped_status_trends \
             ON status_trends.account_id=grouped_status_trends.account_id \
             AND status_trends.score=grouped_status_trends.max_score \
             WHERE status_trends.allowed=TRUE",
        )
        .fetch_all(pool)
        .await?)
    }

    pub async fn by_rank(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_trends ORDER BY rank DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn ranked_below(pool: &PgPool, value: i32) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_trends WHERE rank <= $1"
        )))
        .bind(value)
        .fetch_all(pool)
        .await?)
    }

    pub async fn locales(pool: &PgPool) -> AppResult<Vec<Option<String>>> {
        super::concerns::ranked_trend::locales(pool, "status_trends").await
    }

    pub async fn recalculate_ordered_rank(pool: &PgPool) -> AppResult<u64> {
        super::concerns::ranked_trend::recalculate_ordered_rank(pool, "status_trends").await
    }

    pub async fn status(&self, pool: &PgPool) -> AppResult<super::status::StatusRow> {
        super::status::StatusRow::find(pool, self.status_id).await
    }

    pub async fn account(&self, pool: &PgPool) -> AppResult<super::account::AccountRow> {
        super::account::find(pool, self.account_id).await
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM status_trends WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
