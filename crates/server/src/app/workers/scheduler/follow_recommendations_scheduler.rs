use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::account_summary::AccountSummary;
use crate::models::follow_recommendation::FollowRecommendation;

pub async fn perform(pool: &PgPool) -> AppResult<()> {
    AccountSummary::refresh(pool).await?;
    FollowRecommendation::refresh(pool).await
}
