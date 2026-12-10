use redis::aio::ConnectionManager;

use crate::app::helpers::database_helper::Database;
use crate::error::AppResult;

pub async fn perform(
    database: &Database,
    redis: &mut ConnectionManager,
    account_id: i64,
    year: i32,
) -> AppResult<()> {
    match crate::models::account::find(database.writing(), account_id).await {
        Ok(_) => {}
        Err(crate::error::AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    }
    match crate::app::lib::annual_report::generate(database, account_id, year).await {
        Ok(_) => {
            let mut refresh = crate::models::async_refresh::AsyncRefresh::new(
                redis,
                &crate::app::lib::annual_report::refresh_key(account_id, year),
            )
            .await?;
            refresh.finish(redis).await
        }
        Err(crate::error::AppError::Db(ref error)) if crate::error::is_unique_violation(error) => {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub async fn enqueue(
    redis: &mut ConnectionManager,
    account_id: i64,
    year: i32,
) -> AppResult<Option<String>> {
    Ok(crate::app::workers::perform_async(
        redis,
        crate::app::workers::generate_annual_report(),
        vec![serde_json::json!(account_id), serde_json::json!(year)],
    )
    .await?)
}
