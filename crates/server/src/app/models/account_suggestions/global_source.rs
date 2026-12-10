use sqlx::PgPool;

use super::source::BASE_ACCOUNT_SCOPE;
use crate::error::AppResult;

pub fn content_locale(locale: &str) -> String {
    locale
        .split(['_', '-'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub async fn get(
    pool: &PgPool,
    account_id: i64,
    excluded_ids: &[i64],
    excluded_domains: &[String],
    locale: &str,
    limit: i64,
) -> AppResult<Vec<(i64, Vec<String>)>> {
    let sql = format!(
        "SELECT recommendations.account_id, recommendations.reason \
         FROM global_follow_recommendations recommendations \
         JOIN account_summaries \
           ON account_summaries.account_id = recommendations.account_id \
         WHERE NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions suppressions \
                 WHERE suppressions.account_id = recommendations.account_id) \
           AND recommendations.account_id IN ({BASE_ACCOUNT_SCOPE}) \
         ORDER BY CASE WHEN account_summaries.language = $4 THEN 1 ELSE 2 END ASC, \
                  recommendations.rank DESC LIMIT $5"
    );

    Ok(
        sqlx::query_as::<_, (i64, Option<Vec<String>>)>(sqlx::AssertSqlSafe(&*sql))
            .bind(account_id)
            .bind(excluded_ids)
            .bind(excluded_domains)
            .bind(content_locale(locale))
            .bind(limit)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|(id, reason)| (id, reason.unwrap_or_default()))
            .collect(),
    )
}
