use sqlx::PgPool;

use crate::error::AppResult;

pub const COLUMNS: &str = "preview_card_id, status_id, url";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PreviewCardsStatus {
    pub preview_card_id: i64,
    pub status_id: i64,
    pub url: Option<String>,
}

impl PreviewCardsStatus {
    pub async fn find_by_pair(
        pool: &PgPool,
        preview_card_id: i64,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_cards_statuses \
             WHERE preview_card_id = $1 AND status_id = $2"
        )))
        .bind(preview_card_id)
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        status_id: i64,
        preview_card_id: i64,
        url: Option<&str>,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(
            "INSERT INTO preview_cards_statuses (status_id, preview_card_id, url) \
             VALUES ($1, $2, $3) RETURNING preview_card_id, status_id, url",
        )
        .bind(status_id)
        .bind(preview_card_id)
        .bind(url)
        .fetch_one(pool)
        .await?)
    }

    pub async fn for_status(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_cards_statuses \
             WHERE status_id = $1 ORDER BY preview_card_id"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }
}
