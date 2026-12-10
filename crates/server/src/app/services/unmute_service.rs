use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;

pub async fn lists_with_list_account(
    pool: &PgPool,
    owner_account_id: i64,
    member_account_id: i64,
) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT lists.id FROM lists \
         JOIN list_accounts ON list_accounts.list_id = lists.id \
         WHERE lists.account_id = $1 AND list_accounts.account_id = $2",
    )
    .bind(owner_account_id)
    .bind(member_account_id)
    .fetch_all(pool)
    .await?)
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    target_account_id: i64,
) -> AppResult<()> {
    if !account.is_muting(pool, None, target_account_id).await? {
        return Ok(());
    }

    account.unmute(pool, redis, target_account_id).await?;

    if !account.is_following(pool, None, target_account_id).await? {
        return Ok(());
    }

    workers::perform_async(
        redis,
        workers::merge(),
        vec![
            serde_json::json!(target_account_id),
            serde_json::json!(account.id),
            serde_json::json!("home"),
        ],
    )
    .await?;

    for list_id in lists_with_list_account(pool, account.id, target_account_id).await? {
        workers::perform_async(
            redis,
            workers::merge(),
            vec![
                serde_json::json!(target_account_id),
                serde_json::json!(list_id),
                serde_json::json!("list"),
            ],
        )
        .await?;
    }

    Ok(())
}
