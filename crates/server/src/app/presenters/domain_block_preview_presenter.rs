use sqlx::PgPool;

use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainBlockPreview {
    pub following_count: i64,
    pub followers_count: i64,
}

impl DomainBlockPreview {
    pub async fn load(pool: &PgPool, account_id: i64, domain: Option<&str>) -> AppResult<Self> {
        let following_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM follows \
             JOIN accounts ON accounts.id = follows.target_account_id \
             WHERE follows.account_id = $1 AND accounts.domain IS NOT DISTINCT FROM $2",
        )
        .bind(account_id)
        .bind(domain)
        .fetch_one(pool)
        .await?;
        let followers_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM follows \
             JOIN accounts ON accounts.id = follows.account_id \
             WHERE follows.target_account_id = $1 AND accounts.domain IS NOT DISTINCT FROM $2",
        )
        .bind(account_id)
        .bind(domain)
        .fetch_one(pool)
        .await?;
        Ok(Self {
            following_count,
            followers_count,
        })
    }
}
