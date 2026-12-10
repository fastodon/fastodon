use redis::aio::ConnectionManager;

use crate::error::AppResult;

pub fn relationship_cache_key(account_id: i64, target_account_id: i64) -> String {
    format!("relationships/{account_id}/{target_account_id}")
}

pub async fn remove_relationship_cache(
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
) -> AppResult<()> {
    crate::config::cache::delete(
        redis,
        &relationship_cache_key(account_id, target_account_id),
    )
    .await?;
    crate::config::cache::delete(
        redis,
        &relationship_cache_key(target_account_id, account_id),
    )
    .await?;
    Ok(())
}

pub async fn invalidate_follow_recommendations_cache(
    redis: &mut ConnectionManager,
    account_id: i64,
) -> AppResult<()> {
    crate::config::cache::delete(redis, &format!("follow_recommendations/{account_id}")).await
}

pub async fn invalidate_blocking_cache(
    redis: &mut ConnectionManager,
    account_ids: &[i64],
) -> AppResult<()> {
    for account_id in account_ids {
        crate::config::cache::delete(redis, &format!("exclude_account_ids_for:{account_id}"))
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_array_key_joins_with_slashes() {
        assert_eq!(relationship_cache_key(1, 2), "relationships/1/2");
    }

    #[test]
    fn the_two_directions_are_distinct_keys() {
        assert_ne!(relationship_cache_key(1, 2), relationship_cache_key(2, 1));
    }
}
