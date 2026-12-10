use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};
use crate::models::ip_block::IpBlock;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IpBlockBatch {
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
    pub ip_block_ids: Vec<i64>,
}

impl IpBlockBatch {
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
        let mut records = Vec::new();
        for id in &self.ip_block_ids {
            let record = IpBlock::find(pool, *id).await?;
            authorize_destroy(record.id)?;
            records.push(record);
        }
        for record in records {
            record.destroy(pool).await?;
            ActionLog::create(
                pool,
                NewActionLog {
                    account_id,
                    action: "destroy".to_owned(),
                    target: LogTarget {
                        target_type: Some("IpBlock".to_owned()),
                        target_id: Some(record.id),
                        human_identifier: Some(record.to_log_human_identifier()),
                        ..LogTarget::default()
                    },
                },
            )
            .await?;
        }
        Ok(())
    }
}
