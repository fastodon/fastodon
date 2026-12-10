use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers::user_mail_delivery::{self, Action};
use crate::error::AppResult;

pub const BATCH_SIZE: usize = 1_000;

pub async fn push_bulk_mailer(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    user_ids: &[i64],
    action: impl Fn(i64) -> Action,
    default_locale: &str,
) -> AppResult<()> {
    for chunk in user_ids.chunks(BATCH_SIZE) {
        for user_id in chunk {
            let locale = locale_for(pool, *user_id, default_locale).await?;
            user_mail_delivery::enqueue(redis, *user_id, action(*user_id), &locale, None).await?;
        }
    }
    Ok(())
}

pub async fn locale_for(pool: &PgPool, user_id: i64, fallback: &str) -> AppResult<String> {
    let locale: Option<Option<String>> =
        sqlx::query_scalar("SELECT locale FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(locale
        .flatten()
        .filter(|value| !is_blank(value))
        .unwrap_or_else(|| fallback.to_owned()))
}
