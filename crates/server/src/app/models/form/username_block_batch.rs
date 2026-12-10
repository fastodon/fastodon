use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};
use crate::models::username_block::{self, UsernameBlock};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsernameBlockBatch {
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
    pub username_block_ids: Vec<i64>,
}

impl UsernameBlockBatch {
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
        for id in &self.username_block_ids {
            let record = UsernameBlock::find(pool, *id).await?;
            authorize_destroy(record.id)?;
            records.push(record);
        }
        for record in records {
            username_block::destroy(pool, record.id).await?;
            ActionLog::create(
                pool,
                NewActionLog {
                    account_id,
                    action: "destroy".to_owned(),
                    target: LogTarget {
                        target_type: Some("UsernameBlock".to_owned()),
                        target_id: Some(record.id),
                        human_identifier: Some(record.username),
                        ..LogTarget::default()
                    },
                },
            )
            .await?;
        }
        Ok(())
    }
}
