use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};
use crate::models::poll::PollRow;

pub const COLUMNS: &str = "id, account_id, choice, created_at, poll_id, updated_at, uri";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PollVote {
    pub id: i64,
    pub account_id: i64,
    pub choice: i32,
    pub created_at: NaiveDateTime,
    pub poll_id: i64,
    pub updated_at: NaiveDateTime,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPollVote {
    pub account_id: i64,
    pub choice: i32,
    pub poll_id: i64,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PollVoteChanges {
    pub account_id: Option<i64>,
    pub choice: Option<i32>,
    pub poll_id: Option<i64>,
    pub uri: Option<Option<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    AccountMissing,
    PollMissing,
    Expired,
    InvalidChoice,
    SelfVote,
    AlreadyVoted,
}

pub const MODEL_NAME: &str = "poll_vote";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AccountMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "account", "required",
            ),
            Self::PollMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "poll", "required",
            ),
            Self::Expired => crate::app::lib::validation_error_formatter::Entry::base_message(
                MODEL_NAME,
                "polls.errors.expired",
            ),
            Self::InvalidChoice => {
                crate::app::lib::validation_error_formatter::Entry::base_message(
                    MODEL_NAME,
                    "polls.errors.invalid_choice",
                )
            }
            Self::SelfVote => crate::app::lib::validation_error_formatter::Entry::base_message(
                MODEL_NAME,
                "polls.errors.self_vote",
            ),
            Self::AlreadyVoted => crate::app::lib::validation_error_formatter::Entry::base_message(
                MODEL_NAME,
                "polls.errors.already_voted",
            ),
        }
    }
}

pub fn validation_errors(
    account_id: i64,
    account_exists: bool,
    poll: Option<&PollRow>,
    choice: i32,
    already_voted: bool,
    now: NaiveDateTime,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if !account_exists {
        errors.push(ValidationError::AccountMissing);
    }
    let Some(poll) = poll else {
        errors.push(ValidationError::PollMissing);
        return errors;
    };
    if poll.expires_at.is_some_and(|expires_at| expires_at < now) {
        errors.push(ValidationError::Expired);
    }
    if choice < 0 || choice as usize >= poll.options.len() {
        errors.push(ValidationError::InvalidChoice);
    }
    if poll.account_id == account_id {
        errors.push(ValidationError::SelfVote);
    }
    if already_voted {
        errors.push(ValidationError::AlreadyVoted);
    }
    errors
}

fn validation_error(errors: &[ValidationError]) -> Option<AppError> {
    if errors.is_empty() {
        None
    } else {
        Some(AppError::Validation(
            errors
                .iter()
                .copied()
                .map(ValidationError::message)
                .collect::<Vec<_>>()
                .join(", "),
        ))
    }
}

async fn validate_fields(
    pool: &PgPool,
    account_id: i64,
    poll_id: i64,
    choice: i32,
    excluded_id: Option<i64>,
    now: NaiveDateTime,
) -> AppResult<()> {
    let account_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=$1)")
            .bind(account_id)
            .fetch_one(pool)
            .await?;
    let poll = PollRow::find_optional(pool, poll_id).await?;
    let already_voted = if let Some(poll) = poll.as_ref() {
        if poll.multiple {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM poll_votes \
                 WHERE poll_id=$1 AND account_id=$2 AND choice=$3 \
                 AND ($4::bigint IS NULL OR id<>$4))",
            )
            .bind(poll_id)
            .bind(account_id)
            .bind(choice)
            .bind(excluded_id)
            .fetch_one(pool)
            .await?
        } else {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM poll_votes \
                 WHERE poll_id=$1 AND account_id=$2 AND ($3::bigint IS NULL OR id<>$3))",
            )
            .bind(poll_id)
            .bind(account_id)
            .bind(excluded_id)
            .fetch_one(pool)
            .await?
        }
    } else {
        false
    };
    let errors = validation_errors(
        account_id,
        account_exists,
        poll.as_ref(),
        choice,
        already_voted,
        now,
    );
    if let Some(error) = validation_error(&errors) {
        Err(error)
    } else {
        Ok(())
    }
}

async fn validate_fields_conn(
    conn: &mut sqlx::PgConnection,
    account_id: i64,
    poll_id: i64,
    choice: i32,
    now: NaiveDateTime,
) -> AppResult<()> {
    let account_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=$1)")
            .bind(account_id)
            .fetch_one(&mut *conn)
            .await?;
    let poll = sqlx::query_as::<_, PollRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM polls WHERE id=$1",
        crate::models::poll::COLUMNS
    )))
    .bind(poll_id)
    .fetch_optional(&mut *conn)
    .await?;
    let already_voted = match poll.as_ref() {
        None => false,
        Some(poll) if poll.multiple => {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM poll_votes \
             WHERE poll_id=$1 AND account_id=$2 AND choice=$3)",
            )
            .bind(poll_id)
            .bind(account_id)
            .bind(choice)
            .fetch_one(&mut *conn)
            .await?
        }
        Some(_) => {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM poll_votes WHERE poll_id=$1 AND account_id=$2)",
            )
            .bind(poll_id)
            .bind(account_id)
            .fetch_one(&mut *conn)
            .await?
        }
    };
    let errors = validation_errors(
        account_id,
        account_exists,
        poll.as_ref(),
        choice,
        already_voted,
        now,
    );
    match validation_error(&errors) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

pub async fn create_all(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    poll_id: i64,
    choices: &[i32],
    now: NaiveDateTime,
) -> AppResult<Vec<PollVote>> {
    let mut transaction = pool.begin().await?;
    let mut votes = Vec::with_capacity(choices.len());

    for &choice in choices {
        validate_fields_conn(&mut transaction, account_id, poll_id, choice, now).await?;
        let vote = sqlx::query_as::<_, PollVote>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO poll_votes \
             (account_id,choice,poll_id,uri,created_at,updated_at) \
             VALUES ($1,$2,$3,NULL,$4,$4) RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(choice)
        .bind(poll_id)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await?;
        votes.push(vote);
    }

    transaction.commit().await?;

    for vote in &votes {
        increment_counter_cache(pool, redis, vote.poll_id, vote.choice).await?;
    }

    Ok(votes)
}

async fn increment_counter_cache(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    poll_id: i64,
    choice: i32,
) -> AppResult<()> {
    loop {
        let poll = PollRow::find(pool, poll_id).await?;
        let mut tallies = poll.cached_tallies.clone();
        if tallies.len() <= choice as usize {
            tallies.resize(choice as usize + 1, 0);
        }
        tallies[choice as usize] += 1;
        let votes_count: i64 = tallies.iter().sum();
        let updated = sqlx::query(
            "UPDATE polls SET cached_tallies=$2,votes_count=$3,lock_version=lock_version+1,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 AND lock_version=$4",
        )
        .bind(poll_id)
        .bind(tallies)
        .bind(votes_count)
        .bind(poll.lock_version)
        .execute(pool)
        .await?;
        if updated.rows_affected() == 1 {
            poll.reset_parent_cache(redis).await?;
            return Ok(());
        }
    }
}

impl PollVote {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM poll_votes WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub fn object_type(&self) -> &'static str {
        "vote"
    }

    pub async fn local(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(
            sqlx::query_scalar::<_, Option<String>>("SELECT domain FROM accounts WHERE id=$1")
                .bind(self.account_id)
                .fetch_one(pool)
                .await?
                .is_none(),
        )
    }

    pub async fn poll(&self, pool: &PgPool) -> AppResult<PollRow> {
        PollRow::find(pool, self.poll_id).await
    }

    pub async fn poll_multiple(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(self.poll(pool).await?.multiple)
    }

    pub async fn poll_expired(&self, pool: &PgPool, now: NaiveDateTime) -> AppResult<bool> {
        Ok(self
            .poll(pool)
            .await?
            .expires_at
            .is_some_and(|expires_at| expires_at < now))
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: PollVoteChanges,
        now: NaiveDateTime,
    ) -> AppResult<Self> {
        let account_id = changes.account_id.unwrap_or(self.account_id);
        let choice = changes.choice.unwrap_or(self.choice);
        let poll_id = changes.poll_id.unwrap_or(self.poll_id);
        let uri = changes.uri.unwrap_or_else(|| self.uri.clone());
        validate_fields(pool, account_id, poll_id, choice, Some(self.id), now).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE poll_votes SET account_id=$2,choice=$3,poll_id=$4,uri=$5,updated_at=$6 \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(account_id)
        .bind(choice)
        .bind(poll_id)
        .bind(uri)
        .bind(now)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM poll_votes WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

impl NewPollVote {
    pub async fn create(
        self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        now: NaiveDateTime,
    ) -> AppResult<PollVote> {
        validate_fields(pool, self.account_id, self.poll_id, self.choice, None, now).await?;
        let vote = sqlx::query_as::<_, PollVote>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO poll_votes \
             (account_id,choice,poll_id,uri,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$5) RETURNING {COLUMNS}"
        )))
        .bind(self.account_id)
        .bind(self.choice)
        .bind(self.poll_id)
        .bind(self.uri)
        .bind(now)
        .fetch_one(pool)
        .await?;
        increment_counter_cache(pool, redis, vote.poll_id, vote.choice).await?;
        Ok(vote)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll() -> PollRow {
        PollRow {
            id: 1,
            account_id: 10,
            cached_tallies: vec![0, 0, 0],
            created_at: NaiveDateTime::default(),
            expires_at: None,
            hide_totals: false,
            last_fetched_at: None,
            lock_version: 0,
            multiple: false,
            options: vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
            status_id: 2,
            updated_at: NaiveDateTime::default(),
            voters_count: None,
            votes_count: 0,
        }
    }

    #[test]
    fn validator_and_object_type_match_poll_vote() {
        let now = NaiveDateTime::default();
        let mut poll = poll();
        assert!(validation_errors(11, true, Some(&poll), 1, false, now).is_empty());
        assert_eq!(
            validation_errors(10, true, Some(&poll), -1, true, now),
            [
                ValidationError::InvalidChoice,
                ValidationError::SelfVote,
                ValidationError::AlreadyVoted
            ]
        );
        poll.expires_at = Some(now);
        assert_eq!(
            validation_errors(11, true, Some(&poll), 3, false, now),
            [ValidationError::InvalidChoice]
        );
        poll.expires_at = Some(now - chrono::Duration::seconds(1));
        assert_eq!(
            validation_errors(11, true, Some(&poll), 3, false, now),
            [ValidationError::Expired, ValidationError::InvalidChoice]
        );
        assert_eq!(
            validation_errors(11, false, None, 0, false, now),
            [
                ValidationError::AccountMissing,
                ValidationError::PollMissing
            ]
        );
        let vote = PollVote {
            id: 1,
            account_id: 11,
            choice: 1,
            created_at: now,
            poll_id: 1,
            updated_at: now,
            uri: None,
        };
        assert_eq!(vote.object_type(), "vote");
    }
}
