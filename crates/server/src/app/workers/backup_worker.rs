use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::backup_service;
use crate::app::workers::user_mail_delivery;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::backup::Backup;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    backup_id: i64,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive_id: &str,
    locale: &str,
) -> AppResult<()> {
    let backup = match Backup::find(pool, backup_id).await {
        Ok(backup) => backup,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };
    let Some(user_id) = backup.user_id else {
        return Ok(());
    };
    let account_id = sqlx::query_scalar::<_, i64>("SELECT account_id FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound);
    let Ok(account_id) = account_id else {
        return Ok(());
    };
    let account = match account::find(pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    backup_service::call(
        pool, redis, storage, &backup, &account, renderer, archive_id,
    )
    .await?;

    for other in Backup::for_user(pool, user_id).await? {
        if other.id != backup.id {
            other.destroy(pool, storage).await?;
        }
    }

    user_mail_delivery::enqueue(
        redis,
        user_id,
        user_mail_delivery::Action::BackupReady { backup_id },
        locale,
        None,
    )
    .await?;

    Ok(())
}

pub async fn retries_exhausted(
    pool: &PgPool,
    storage: &Storage<'_>,
    backup_id: i64,
) -> AppResult<()> {
    match Backup::find(pool, backup_id).await {
        Ok(backup) => backup.destroy(pool, storage).await,
        Err(AppError::NotFound) => Ok(()),
        Err(error) => Err(error),
    }
}
