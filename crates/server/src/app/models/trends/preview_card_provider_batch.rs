use chrono::Utc;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::preview_card_provider::{PreviewCardProvider, COLUMNS};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewCardProviderBatch {
    pub preview_card_provider_ids: Vec<i64>,
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
}

impl PreviewCardProviderBatch {
    pub async fn save(
        &self,
        pool: &PgPool,
        authorize: impl Fn(&PreviewCardProvider) -> AppResult<()>,
    ) -> AppResult<()> {
        if !matches!(self.action.as_deref(), Some("approve" | "reject")) {
            return Ok(());
        }
        let providers = sqlx::query_as::<_, PreviewCardProvider>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_providers WHERE id=ANY($1)"
        )))
        .bind(&self.preview_card_provider_ids)
        .fetch_all(pool)
        .await?;
        for provider in &providers {
            authorize(provider)?;
        }
        let time = Utc::now().naive_utc();
        sqlx::query(
            "UPDATE preview_card_providers SET trendable=$2,reviewed_at=$3,updated_at=$3 \
             WHERE id=ANY($1)",
        )
        .bind(&self.preview_card_provider_ids)
        .bind(self.action.as_deref() == Some("approve"))
        .bind(time)
        .execute(pool)
        .await?;
        Ok(())
    }
}
