use sqlx::PgPool;

use crate::error::AppResult;

pub const KEY: &str = "friends_of_friends";

pub const SOURCE_QUERY: &str = "WITH first_degree AS (\
        SELECT target_account_id \
        FROM follows \
        JOIN accounts AS target_accounts ON follows.target_account_id = target_accounts.id \
        WHERE account_id = $1 \
          AND NOT target_accounts.hide_collections \
    ) \
    SELECT accounts.id, COUNT(*) AS frequency, account_stats.followers_count as followers_count \
    FROM accounts \
    JOIN follows ON follows.target_account_id = accounts.id \
    JOIN account_stats ON account_stats.account_id = accounts.id \
    LEFT OUTER JOIN follow_recommendation_mutes \
      ON follow_recommendation_mutes.target_account_id = accounts.id \
     AND follow_recommendation_mutes.account_id = $1 \
    WHERE follows.account_id IN (SELECT * FROM first_degree) \
      AND NOT EXISTS (SELECT 1 FROM blocks b \
            WHERE b.target_account_id = follows.target_account_id AND b.account_id = $1) \
      AND NOT EXISTS (SELECT 1 FROM blocks b \
            WHERE b.target_account_id = $1 AND b.account_id = follows.target_account_id) \
      AND NOT EXISTS (SELECT 1 FROM mutes m \
            WHERE m.target_account_id = follows.target_account_id AND m.account_id = $1) \
      AND (accounts.domain IS NULL OR NOT EXISTS (SELECT 1 FROM account_domain_blocks b \
            WHERE b.account_id = $1 AND b.domain = accounts.domain)) \
      AND NOT EXISTS (SELECT 1 FROM follows f \
            WHERE f.target_account_id = follows.target_account_id AND f.account_id = $1) \
      AND NOT EXISTS (SELECT 1 FROM follow_requests f \
            WHERE f.target_account_id = follows.target_account_id AND f.account_id = $1) \
      AND follows.target_account_id <> $1 \
      AND accounts.discoverable \
      AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
      AND accounts.silenced_at IS NULL \
      AND accounts.moved_to_account_id IS NULL \
      AND accounts.memorial = FALSE \
      AND follow_recommendation_mutes.target_account_id IS NULL \
    GROUP BY accounts.id, account_stats.id \
    ORDER BY frequency DESC, account_stats.followers_count ASC \
    LIMIT $2";

pub async fn source_query(
    pool: &PgPool,
    account_id: i64,
    limit: i64,
) -> AppResult<Vec<(i64, i64, i64)>> {
    Ok(sqlx::query_as::<_, (i64, i64, i64)>(SOURCE_QUERY)
        .bind(account_id)
        .bind(limit)
        .fetch_all(pool)
        .await?)
}

pub async fn get(
    pool: &PgPool,
    account_id: i64,
    limit: i64,
) -> AppResult<Vec<(i64, &'static str)>> {
    Ok(source_query(pool, account_id, limit)
        .await?
        .into_iter()
        .map(|(id, _, _)| (id, KEY))
        .collect())
}
