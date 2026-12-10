use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::mute::Mute;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    target_account_id: i64,
    notifications: Option<bool>,
    duration_seconds: i64,
) -> AppResult<Option<Mute>> {
    if account.id == target_account_id {
        return Ok(None);
    }

    let mute = account
        .mute(
            pool,
            redis,
            target_account_id,
            notifications,
            duration_seconds,
        )
        .await?;

    let worker = if mute.hide_notifications {
        workers::block()
    } else {
        workers::mute()
    };
    workers::perform_async(
        redis,
        worker,
        vec![
            serde_json::json!(account.id),
            serde_json::json!(target_account_id),
        ],
    )
    .await?;

    if duration_seconds != 0 {
        workers::perform_in(
            redis,
            workers::delete_mute(),
            duration_seconds as f64,
            vec![serde_json::json!(mute.id)],
        )
        .await?;
    }

    Ok(Some(mute))
}
