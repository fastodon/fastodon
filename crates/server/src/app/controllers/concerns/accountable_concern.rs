use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};

pub async fn log_action(
    pool: &PgPool,
    account_id: i64,
    action: &str,
    target: LogTarget,
) -> AppResult<ActionLog> {
    ActionLog::create(
        pool,
        NewActionLog {
            account_id,
            action: action.to_owned(),
            target,
        },
    )
    .await
}
