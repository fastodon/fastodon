use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusFilterBatchAction {
    pub current_account_id: Option<i64>,
    pub action_type: Option<String>,
    pub status_filter_ids: Vec<i64>,
    pub filter_id: Option<i64>,
}

impl StatusFilterBatchAction {
    pub async fn save(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        if self.status_filter_ids.is_empty() {
            return Ok(());
        }
        if self.action_type.as_deref() != Some("remove") {
            return Ok(());
        }
        let current_account_id = self.current_account_id.ok_or(AppError::NotFound)?;
        let filter_id = self.filter_id.ok_or(AppError::NotFound)?;
        let owns_filter: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM custom_filters WHERE id=$1 AND account_id=$2)",
        )
        .bind(filter_id)
        .bind(current_account_id)
        .fetch_one(pool)
        .await?;
        if !owns_filter {
            return Err(AppError::NotFound);
        }
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM custom_filter_statuses \
             WHERE custom_filter_id=$1 AND id=ANY($2)",
        )
        .bind(filter_id)
        .bind(&self.status_filter_ids)
        .fetch_all(pool)
        .await?;
        for id in ids {
            let row = super::super::custom_filter_status::CustomFilterStatus::find_for_account(
                pool,
                current_account_id,
                id,
            )
            .await?;
            row.destroy(pool, redis).await?;
        }
        Ok(())
    }
}
