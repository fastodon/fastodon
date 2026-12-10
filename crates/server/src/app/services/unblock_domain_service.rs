use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::domain_block::Severity;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RemovedDomainBlock {
    pub id: i64,
    pub domain: String,
    pub severity: Option<i32>,
    pub created_at: NaiveDateTime,
}

pub async fn call(pool: &PgPool, domain_block_id: i64) -> AppResult<RemovedDomainBlock> {
    let block = sqlx::query_as::<_, RemovedDomainBlock>(
        "SELECT id, domain, severity, created_at FROM domain_blocks WHERE id = $1",
    )
    .bind(domain_block_id)
    .fetch_optional(pool)
    .await?
    .ok_or(AppError::NotFound)?;
    let severity = Severity::from_i32(block.severity.unwrap_or(Severity::Silence.as_i32()))
        .unwrap_or(Severity::Silence);

    if severity != Severity::Noop {
        sqlx::query(
            "UPDATE accounts SET silenced_at = NULL \
             WHERE (domain = $1 OR domain LIKE '%.' || $1) AND silenced_at = $2",
        )
        .bind(&block.domain)
        .bind(block.created_at)
        .execute(pool)
        .await?;
    }
    if severity == Severity::Suspend {
        sqlx::query(
            "UPDATE accounts SET suspended_at = NULL, suspension_origin = NULL \
             WHERE (domain = $1 OR domain LIKE '%.' || $1) AND suspended_at = $2",
        )
        .bind(&block.domain)
        .bind(block.created_at)
        .execute(pool)
        .await?;
    }
    sqlx::query("DELETE FROM domain_blocks WHERE id = $1")
        .bind(block.id)
        .execute(pool)
        .await?;
    Ok(block)
}
