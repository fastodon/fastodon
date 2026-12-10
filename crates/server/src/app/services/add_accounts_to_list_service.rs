use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::list::List;
use crate::models::list_account::ListAccount;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    list: &List,
    account_ids: &[i64],
) -> AppResult<Option<Vec<Option<String>>>> {
    if account_ids.is_empty() {
        return Ok(None);
    }
    let mut transaction = pool.begin().await?;
    for account_id in account_ids {
        ListAccount::create_in(&mut transaction, list.id, *account_id).await?;
    }
    transaction.commit().await?;

    let active_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT account_id FROM list_accounts \
         WHERE list_id = $1 AND account_id = ANY($2) AND follow_id IS NOT NULL",
    )
    .bind(list.id)
    .bind(account_ids)
    .fetch_all(pool)
    .await?;
    let args = active_ids
        .into_iter()
        .map(|account_id| {
            vec![
                serde_json::Value::from(account_id),
                serde_json::Value::from(list.id),
                serde_json::Value::from("list"),
            ]
        })
        .collect();
    Ok(Some(
        crate::app::workers::perform_bulk(redis, crate::app::workers::merge(), args).await?,
    ))
}
