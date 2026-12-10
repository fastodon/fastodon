use sqlx::PgPool;

use super::source::BASE_ACCOUNT_SCOPE;
use crate::error::AppResult;

pub const KEY: &str = "fasp";

pub fn is_enabled() -> bool {
    let env = crate::config::env::process();
    let features = crate::support::feature::enabled_features(crate::config::env::get(
        env,
        "EXPERIMENTAL_FEATURES",
    ));
    crate::support::feature::feature_enabled("fasp", &features)
}

pub async fn get(
    pool: &PgPool,
    account_id: i64,
    excluded_ids: &[i64],
    excluded_domains: &[String],
    limit: i64,
) -> AppResult<Vec<(i64, &'static str)>> {
    if !is_enabled() {
        return Ok(Vec::new());
    }

    let sql = format!(
        "{BASE_ACCOUNT_SCOPE} AND accounts.id IN (\
           SELECT recommended_account_id FROM fasp_follow_recommendations \
           WHERE requesting_account_id = $1 ORDER BY created_at DESC) \
         ORDER BY accounts.id LIMIT $4"
    );

    Ok(sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(&*sql))
        .bind(account_id)
        .bind(excluded_ids)
        .bind(excluded_domains)
        .bind(limit)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|id| (id, KEY))
        .collect())
}
