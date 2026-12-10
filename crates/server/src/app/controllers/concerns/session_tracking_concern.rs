use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::session_activation::SessionActivation;

pub const SESSION_UPDATE_FREQUENCY: Duration = Duration::hours(24);

pub fn session_needs_update(session: Option<&SessionActivation>, now: DateTime<Utc>) -> bool {
    session.is_some_and(|session| session.updated_at < (now - SESSION_UPDATE_FREQUENCY).naive_utc())
}

pub async fn set_session_activity(
    pool: &PgPool,
    session: Option<&mut SessionActivation>,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if !session_needs_update(session.as_deref(), now) {
        return Ok(());
    }
    if let Some(session) = session {
        session.touch(pool, now).await?;
    }
    Ok(())
}
