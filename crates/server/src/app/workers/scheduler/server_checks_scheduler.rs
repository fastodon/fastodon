//! `Scheduler::ServerChecksScheduler`: runs the server checks that run in the background.

use chrono::{Duration, Utc};

use crate::error::AppResult;
use crate::models::admin_server_check::{Context, ServerCheck, Status};

pub async fn perform(context: &Context<'_>) -> AppResult<()> {
    let an_hour_ago = Utc::now().naive_utc() - Duration::hours(1);
    for mut check in ServerCheck::checks(context.pool).await? {
        if !check.is_async() {
            continue;
        }
        if check.status == Status::Running
            && check
                .updated_at
                .is_some_and(|updated_at| updated_at > an_hour_ago)
        {
            continue;
        }

        check.running(context.pool).await?;
        if let Some(message) = check.run(context).await {
            tracing::error!("Error running ServerCheck '{}': {message}", check.key);
        }
        check.save(context.pool).await?;
    }
    Ok(())
}
