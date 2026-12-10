use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::list::List;
use crate::models::list_account::{ListAccount, COLUMNS};

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    list: &List,
    account_ids: &[i64],
) -> AppResult<Option<Vec<ListAccount>>> {
    if account_ids.is_empty() {
        return Ok(None);
    }
    let rows = sqlx::query_as::<_, ListAccount>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM list_accounts WHERE list_id = $1 AND account_id = ANY($2)"
    )))
    .bind(list.id)
    .bind(account_ids)
    .fetch_all(pool)
    .await?;
    let args = rows
        .iter()
        .filter(|row| row.follow_id.is_some())
        .map(|row| {
            vec![
                serde_json::Value::from(row.account_id),
                serde_json::Value::from(list.id),
                serde_json::Value::from("list"),
            ]
        })
        .collect();
    crate::app::workers::perform_bulk(redis, crate::app::workers::unmerge(), args).await?;
    for row in &rows {
        row.destroy(pool).await?;
    }
    Ok(Some(rows))
}
