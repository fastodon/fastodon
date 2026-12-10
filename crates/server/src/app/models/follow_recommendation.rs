use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "account_id, rank::double precision AS rank, reason";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct FollowRecommendation {
    pub account_id: i64,
    pub rank: f64,
    pub reason: Vec<String>,
}

impl FollowRecommendation {
    pub async fn find(pool: &PgPool, account_id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM global_follow_recommendations WHERE account_id=$1"
        )))
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn all(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM global_follow_recommendations ORDER BY rank DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn unsuppressed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM global_follow_recommendations recommendations \
             WHERE NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions suppressions \
             WHERE suppressions.account_id=recommendations.account_id) ORDER BY rank DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn localized(pool: &PgPool, locale: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(
            "SELECT recommendations.account_id,recommendations.rank::double precision AS rank,\
             recommendations.reason FROM global_follow_recommendations recommendations \
             JOIN account_summaries ON account_summaries.account_id=recommendations.account_id \
             WHERE NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions suppressions \
             WHERE suppressions.account_id=recommendations.account_id) \
             ORDER BY CASE WHEN account_summaries.language=$1 THEN 1 ELSE 2 END ASC"
                .to_string(),
        ))
        .bind(locale)
        .fetch_all(pool)
        .await?)
    }

    pub async fn account_summary(
        &self,
        pool: &PgPool,
    ) -> AppResult<Option<super::account_summary::AccountSummary>> {
        super::account_summary::AccountSummary::find(pool, self.account_id).await
    }

    pub async fn account(&self, pool: &PgPool) -> AppResult<super::account::AccountRow> {
        super::account::find(pool, self.account_id).await
    }

    pub fn readonly(&self) -> bool {
        super::concerns::database_view_record::readonly()
    }

    pub async fn refresh(pool: &PgPool) -> AppResult<()> {
        let exists: bool =
            sqlx::query_scalar("SELECT to_regclass('global_follow_recommendations') IS NOT NULL")
                .fetch_one(pool)
                .await?;
        if !exists {
            return Ok(());
        }
        let mut transaction = pool.begin().await?;
        sqlx::query("UPDATE global_follow_recommendations SET stale = TRUE")
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "INSERT INTO global_follow_recommendations (account_id, rank, reason) \
             SELECT account_id, sum(rank), array_agg(reason) FROM ( \
               SELECT account_summaries.account_id, \
                      count(follows.id) / (1.0 + count(follows.id)) AS rank, \
                      'most_followed'::character varying AS reason \
               FROM follows \
               JOIN account_summaries ON account_summaries.account_id = follows.target_account_id \
               JOIN users ON users.account_id = follows.account_id \
               WHERE users.current_sign_in_at >= ((now() AT TIME ZONE 'UTC') - interval '30 days') \
                 AND account_summaries.sensitive = FALSE \
                 AND NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions suppressions \
                                 WHERE suppressions.account_id = follows.target_account_id) \
               GROUP BY account_summaries.account_id HAVING count(follows.id) >= 5 \
               UNION ALL \
               SELECT account_summaries.account_id, \
                      sum(status_stats.reblogs_count + status_stats.favourites_count) / \
                        (1.0 + sum(status_stats.reblogs_count + status_stats.favourites_count)), \
                      'most_interactions'::character varying \
               FROM status_stats \
               JOIN statuses ON statuses.id = status_stats.status_id \
               JOIN account_summaries ON account_summaries.account_id = statuses.account_id \
               WHERE statuses.id >= ((date_part('epoch', now() - interval '30 days') * 1000)::bigint << 16) \
                 AND account_summaries.sensitive = FALSE \
                 AND NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions suppressions \
                                 WHERE suppressions.account_id = statuses.account_id) \
               GROUP BY account_summaries.account_id \
               HAVING sum(status_stats.reblogs_count + status_stats.favourites_count) >= 5 \
             ) candidates GROUP BY account_id ORDER BY sum(rank) DESC \
             ON CONFLICT (account_id) DO UPDATE \
             SET rank = EXCLUDED.rank, reason = EXCLUDED.reason, stale = FALSE",
        )
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM global_follow_recommendations WHERE stale = TRUE")
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }
}
