//! `RelayPreference`: whether an account has opted in to a relay that requires it.

use sqlx::PgPool;

use crate::error::AppResult;

/// `RelayPreference.where(account:, enabled: true).pluck(:relay_id)`.
pub async fn enabled_relay_ids(pool: &PgPool, account_id: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT relay_id FROM relay_preferences WHERE account_id=$1 AND enabled ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?)
}

/// One preference row with its relay's actor, as `includes(:relay)` loads it for the batch form.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct WithRelayActor {
    pub id: i64,
    pub relay_id: i64,
    pub relay_account_id: i64,
}

/// The account's preferences in one enabled state, inside or outside `relay_ids`, in id order
/// (`find_each`).
pub async fn with_relay_actor(
    pool: &PgPool,
    account_id: i64,
    enabled: bool,
    relay_ids: &[i64],
    within: bool,
) -> AppResult<Vec<WithRelayActor>> {
    let membership = if within {
        "relay_preferences.relay_id = ANY($3)"
    } else {
        "NOT (relay_preferences.relay_id = ANY($3))"
    };
    Ok(sqlx::query_as::<_, WithRelayActor>(sqlx::AssertSqlSafe(format!(
        "SELECT relay_preferences.id, relay_preferences.relay_id, relays.account_id AS relay_account_id \
         FROM relay_preferences JOIN relays ON relays.id = relay_preferences.relay_id \
         WHERE relay_preferences.account_id=$1 AND relay_preferences.enabled=$2 AND {membership} \
         ORDER BY relay_preferences.id"
    )))
    .bind(account_id)
    .bind(enabled)
    .bind(relay_ids)
    .fetch_all(pool)
    .await?)
}

/// `preference.update!(enabled:)`.
pub async fn set_enabled(pool: &PgPool, id: i64, enabled: bool) -> AppResult<()> {
    sqlx::query(
        "UPDATE relay_preferences SET enabled=$2, updated_at=(now() AT TIME ZONE 'UTC') \
         WHERE id=$1 AND enabled IS DISTINCT FROM $2",
    )
    .bind(id)
    .bind(enabled)
    .execute(pool)
    .await?;
    Ok(())
}

/// `RelayPreference.upsert_all(relay_ids.map { ... enabled: true }, unique_by: %w(account_id
/// relay_id))`: `updated_at` only moves for a row whose `enabled` changes.
pub async fn upsert_enabled(pool: &PgPool, account_id: i64, relay_ids: &[i64]) -> AppResult<()> {
    upsert(pool, account_id, relay_ids, true).await
}

/// `RelayPreference.upsert({ relay_id:, account_id:, enabled: }, unique_by: %w(account_id
/// relay_id))` for each relay.
pub async fn upsert(
    pool: &PgPool,
    account_id: i64,
    relay_ids: &[i64],
    enabled: bool,
) -> AppResult<()> {
    if relay_ids.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO relay_preferences (account_id, relay_id, enabled, created_at, updated_at) \
         SELECT $1, relay_id, $3, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC') \
         FROM unnest($2::bigint[]) AS relay_id \
         ON CONFLICT (account_id, relay_id) DO UPDATE SET \
         updated_at = CASE WHEN relay_preferences.enabled IS DISTINCT FROM excluded.enabled \
         THEN excluded.updated_at ELSE relay_preferences.updated_at END, \
         enabled = excluded.enabled",
    )
    .bind(account_id)
    .bind(relay_ids)
    .bind(enabled)
    .execute(pool)
    .await?;
    Ok(())
}
