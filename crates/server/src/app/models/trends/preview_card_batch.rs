use chrono::Utc;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::preview_card::{self, PreviewCard};
use crate::models::preview_card_provider::PreviewCardProvider;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewCardBatch {
    pub preview_card_ids: Vec<i64>,
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
    pub precision: Option<String>,
}

impl PreviewCardBatch {
    pub async fn save(
        &self,
        pool: &PgPool,
        authorize_card: impl Fn(&PreviewCard) -> AppResult<()>,
        authorize_provider: impl Fn(&PreviewCardProvider) -> AppResult<()>,
    ) -> AppResult<()> {
        let cards = self.cards(pool).await?;
        match self.action.as_deref() {
            Some("approve") | Some("reject") => {
                for card in &cards {
                    authorize_card(card)?;
                }
                sqlx::query("UPDATE preview_cards SET trendable=$2 WHERE id=ANY($1)")
                    .bind(&self.preview_card_ids)
                    .bind(self.action.as_deref() == Some("approve"))
                    .execute(pool)
                    .await?;
            }
            Some("approve_providers") | Some("reject_providers") => {
                let mut domains = Vec::new();
                for card in &cards {
                    if let Some(domain) = preview_card::domain(&card.url) {
                        if !domains.contains(&domain) {
                            domains.push(domain);
                        }
                    }
                }
                let time = Utc::now().naive_utc();
                let trendable = self.action.as_deref() == Some("approve_providers");
                for domain in domains {
                    let provider =
                        match PreviewCardProvider::matching_domain(pool, Some(&domain)).await? {
                            Some(provider) => provider,
                            None => PreviewCardProvider::create(pool, &domain).await?.map_err(
                                |error| crate::error::AppError::Validation(error.to_string()),
                            )?,
                        };
                    authorize_provider(&provider)?;
                    provider.update_review(pool, trendable, time).await?;
                }
                sqlx::query("UPDATE preview_cards SET trendable=NULL WHERE id=ANY($1)")
                    .bind(&self.preview_card_ids)
                    .execute(pool)
                    .await?;
            }
            _ => {}
        }
        Ok(())
    }

    async fn cards(&self, pool: &PgPool) -> AppResult<Vec<PreviewCard>> {
        Ok(
            sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM preview_cards WHERE id=ANY($1)",
                preview_card::CARD_COLUMNS
            )))
            .bind(&self.preview_card_ids)
            .fetch_all(pool)
            .await?,
        )
    }
}
