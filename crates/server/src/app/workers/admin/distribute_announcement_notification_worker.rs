use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers::concerns::bulk_mailing_concern;
use crate::app::workers::user_mail_delivery::Action;
use crate::error::{AppError, AppResult};
use crate::models::announcement::{self, Announcement};

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    announcement_id: i64,
    default_locale: &str,
) -> AppResult<()> {
    match Announcement::find(pool, announcement_id).await {
        Ok(_) => {}
        Err(AppError::NotFound) | Err(AppError::Db(sqlx::Error::RowNotFound)) => return Ok(()),
        Err(error) => return Err(error),
    }

    let user_ids = announcement::scope_for_notification(pool).await?;

    bulk_mailing_concern::push_bulk_mailer(
        pool,
        redis,
        &user_ids,
        |_| Action::AnnouncementPublished { announcement_id },
        default_locale,
    )
    .await
}
