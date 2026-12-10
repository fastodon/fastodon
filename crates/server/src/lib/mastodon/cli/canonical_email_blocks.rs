use sqlx::PgPool;

use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Blocked,
    NotBlocked,
    Unblocked,
}

pub async fn find(pool: &PgPool, email: &str) -> AppResult<Outcome> {
    Ok(
        if crate::models::canonical_email_block::is_blocked(pool, email).await? {
            Outcome::Blocked
        } else {
            Outcome::NotBlocked
        },
    )
}

pub async fn remove(pool: &PgPool, email: &str) -> AppResult<Outcome> {
    Ok(
        if crate::models::canonical_email_block::destroy_matching_email(pool, email).await? > 0 {
            Outcome::Unblocked
        } else {
            Outcome::NotBlocked
        },
    )
}

pub fn message(email: &str, outcome: Outcome) -> String {
    match outcome {
        Outcome::Blocked => format!("{email} is blocked"),
        Outcome::NotBlocked => format!("{email} is not blocked"),
        Outcome::Unblocked => format!("Unblocked {email}"),
    }
}
