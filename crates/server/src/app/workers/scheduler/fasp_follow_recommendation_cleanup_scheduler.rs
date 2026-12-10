use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::fasp::follow_recommendation::FollowRecommendation;

pub async fn perform(pool: &PgPool, fasp_enabled: bool, now: DateTime<Utc>) -> AppResult<()> {
    if !fasp_enabled {
        return Ok(());
    }

    let ids = FollowRecommendation::outdated_ids(pool, now).await?;
    if ids.is_empty() {
        return Ok(());
    }

    sqlx::query("DELETE FROM fasp_follow_recommendations WHERE id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await?;
    Ok(())
}
