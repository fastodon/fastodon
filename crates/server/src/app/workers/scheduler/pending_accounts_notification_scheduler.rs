//! `Scheduler::PendingAccountsNotificationScheduler`: tells the staff, in one mail, about the
//! sign-ups awaiting approval that never sent a confirmation e-mail (their creation postponed it).
//! The others are reported by the confirmation flow.

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;

pub const RESUME_KEY: &str = "pending_accounts_notification_scheduler:resume_at_user_id";

/// `ex: 1.week`.
const RESUME_TTL_SECONDS: u64 = 7 * 24 * 60 * 60;

pub async fn perform(pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
    let stored: Option<String> = redis::cmd("GET").arg(RESUME_KEY).query_async(redis).await?;
    let mut resume_at_user_id = stored.as_deref().map(crate::vendor::ruby_coerce::to_i);

    // `User.pending.where(confirmation_sent_at: nil).where(id: resume_at_user_id...)`.
    let users: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT id, account_id FROM users WHERE approved = FALSE \
         AND confirmation_sent_at IS NULL AND ($1::bigint IS NULL OR id >= $1) ORDER BY id ASC",
    )
    .bind(resume_at_user_id)
    .fetch_all(pool)
    .await?;

    if let Some((last_id, _)) = users.last() {
        let account_ids: Vec<i64> = users.iter().map(|(_, account_id)| *account_id).collect();
        notify_staff_about_pending_accounts(pool, redis, &account_ids).await?;
        resume_at_user_id = Some(last_id + 1);
    }

    // Redis stores a nil id as an empty string, which reads back as 0.
    redis::cmd("SET")
        .arg(RESUME_KEY)
        .arg(
            resume_at_user_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
        )
        .arg("EX")
        .arg(RESUME_TTL_SECONDS)
        .query_async::<()>(redis)
        .await?;
    Ok(())
}

async fn notify_staff_about_pending_accounts(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_ids: &[i64],
) -> AppResult<()> {
    for recipient in crate::models::user::pending_account_mail_recipients(pool).await? {
        crate::app::workers::admin_mail_delivery::enqueue(
            redis,
            recipient,
            crate::app::workers::admin_mail_delivery::Action::NewPendingAccounts {
                account_ids: account_ids.to_vec(),
            },
            &crate::models::user::mailer_locale(),
        )
        .await?;
    }
    Ok(())
}
