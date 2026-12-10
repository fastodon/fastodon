use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};
use crate::models::email_domain_block::EmailDomainBlockRow;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmailDomainBlockBatch {
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
    pub email_domain_block_ids: Vec<i64>,
}

impl EmailDomainBlockBatch {
    pub async fn save(
        &self,
        pool: &PgPool,
        authorize_destroy: impl Fn(i64) -> AppResult<()>,
    ) -> AppResult<()> {
        if self.action.as_deref() != Some("delete") {
            return Ok(());
        }
        let account_id = self
            .current_account_id
            .ok_or(crate::error::AppError::NotFound)?;
        for id in &self.email_domain_block_ids {
            let record = EmailDomainBlockRow::find(pool, *id).await?;
            authorize_destroy(record.id)?;
            record.destroy(pool).await?;
            ActionLog::create(
                pool,
                NewActionLog {
                    account_id,
                    action: "destroy".to_owned(),
                    target: LogTarget {
                        target_type: Some("EmailDomainBlock".to_owned()),
                        target_id: Some(record.id),
                        human_identifier: Some(record.domain),
                        ..LogTarget::default()
                    },
                },
            )
            .await?;
        }
        Ok(())
    }
}
