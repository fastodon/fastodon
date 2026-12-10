use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, allowed, language, preview_card_id, rank, score";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PreviewCardTrend {
    pub id: i64,
    pub allowed: bool,
    pub language: Option<String>,
    pub preview_card_id: i64,
    pub rank: i32,
    pub score: f64,
}

impl PreviewCardTrend {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_trends WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_preview_card(
        pool: &PgPool,
        preview_card_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_trends WHERE preview_card_id=$1"
        )))
        .bind(preview_card_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        preview_card_id: i64,
        allowed: bool,
        language: Option<&str>,
        rank: i32,
        score: f64,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO preview_card_trends (preview_card_id,allowed,language,rank,score) \
             VALUES ($1,$2,$3,$4,$5) RETURNING {COLUMNS}"
        )))
        .bind(preview_card_id)
        .bind(allowed)
        .bind(language)
        .bind(rank)
        .bind(score)
        .fetch_one(pool)
        .await?)
    }

    pub async fn allowed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope_allowed(pool, true).await
    }

    pub async fn not_allowed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope_allowed(pool, false).await
    }

    async fn scope_allowed(pool: &PgPool, allowed: bool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_trends WHERE allowed=$1"
        )))
        .bind(allowed)
        .fetch_all(pool)
        .await?)
    }

    pub async fn by_rank(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_trends ORDER BY rank DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn ranked_below(pool: &PgPool, value: i32) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_trends WHERE rank <= $1"
        )))
        .bind(value)
        .fetch_all(pool)
        .await?)
    }

    pub async fn locales(pool: &PgPool) -> AppResult<Vec<Option<String>>> {
        super::concerns::ranked_trend::locales(pool, "preview_card_trends").await
    }

    pub async fn recalculate_ordered_rank(pool: &PgPool) -> AppResult<u64> {
        super::concerns::ranked_trend::recalculate_ordered_rank(pool, "preview_card_trends").await
    }

    pub async fn preview_card(&self, pool: &PgPool) -> AppResult<super::preview_card::PreviewCard> {
        super::preview_card::PreviewCard::find(pool, self.preview_card_id).await
    }

    pub async fn update_allowed(&self, pool: &PgPool, allowed: bool) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE preview_card_trends SET allowed=$2 WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(allowed)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM preview_card_trends WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
