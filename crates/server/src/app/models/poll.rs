use crate::error::{AppError, AppResult};
use crate::models::expireable;
use crate::vendor::ruby_string::is_blank;
use chrono::{NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

pub const MAKE_FETCH_HAPPEN_SECONDS: f64 = 60.0;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LoadedOption {
    pub id: String,
    pub title: String,
    pub votes_count: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Poll {
    pub account_id: i64,
    pub options: Vec<String>,
    pub cached_tallies: Vec<i64>,
    pub votes_count: i64,
    pub voters_count: Option<i64>,
    pub hide_totals: bool,
    pub multiple: bool,
    pub remote: bool,
    pub expires_at: Option<f64>,
    pub created_at: f64,
    pub last_fetched_at: Option<f64>,
}

impl Poll {
    pub fn expires(&self) -> bool {
        expireable::expires(self.expires_at)
    }

    pub fn expired(&self, now: f64) -> bool {
        expireable::expired(self.expires_at, now)
    }

    pub fn expires_in(&self) -> Option<i64> {
        expireable::expires_in(self.expires_at, self.created_at)
    }

    pub fn show_totals_now(&self, now: f64) -> bool {
        self.expired(now) || !self.hide_totals
    }

    pub fn loaded_options(&self, now: f64) -> Vec<LoadedOption> {
        let show = self.show_totals_now(now);

        self.options
            .iter()
            .enumerate()
            .map(|(key, title)| LoadedOption {
                id: key.to_string(),
                title: title.clone(),
                votes_count: if show {
                    Some(self.cached_tallies.get(key).copied().unwrap_or(0))
                } else {
                    None
                },
            })
            .collect()
    }

    pub fn possibly_stale(&self, now: f64) -> bool {
        self.remote
            && self.last_fetched_before_expiration()
            && self.time_passed_since_last_fetch(now)
    }

    fn last_fetched_before_expiration(&self) -> bool {
        match (self.last_fetched_at, self.expires_at) {
            (None, _) | (_, None) => true,
            (Some(fetched), Some(expires)) => fetched < expires,
        }
    }

    fn time_passed_since_last_fetch(&self, now: f64) -> bool {
        match self.last_fetched_at {
            None => true,
            Some(fetched) => fetched < now - MAKE_FETCH_HAPPEN_SECONDS,
        }
    }

    pub fn voted(&self, viewer_account_id: i64, has_vote: bool) -> bool {
        viewer_account_id == self.account_id || has_vote
    }

    pub fn prepare_options(&mut self) {
        self.options = self
            .options
            .iter()
            .map(|option| option.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0'))
            .filter(|stripped| !is_blank(stripped))
            .map(str::to_owned)
            .collect();
    }

    pub fn prepare_cached_tallies(&mut self) {
        if self.cached_tallies.is_empty() {
            self.cached_tallies = vec![0; self.options.len()];
        }
    }

    pub fn prepare_votes_count(&mut self) {
        if !self.cached_tallies.is_empty() {
            self.votes_count = self.cached_tallies.iter().sum();
        }
    }

    pub fn reset_votes(&mut self) {
        self.cached_tallies = vec![0; self.options.len()];
        self.votes_count = 0;
        self.voters_count = Some(0);
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct PollRow {
    pub id: i64,
    pub account_id: i64,
    pub cached_tallies: Vec<i64>,
    pub created_at: NaiveDateTime,
    pub expires_at: Option<NaiveDateTime>,
    pub hide_totals: bool,
    pub last_fetched_at: Option<NaiveDateTime>,
    pub lock_version: i32,
    pub multiple: bool,
    pub options: Vec<String>,
    pub status_id: i64,
    pub updated_at: NaiveDateTime,
    pub voters_count: Option<i64>,
    pub votes_count: i64,
}

#[derive(Clone, Debug)]
pub struct NewPoll {
    pub account_id: i64,
    pub status_id: i64,
    pub options: Vec<String>,
    pub cached_tallies: Vec<i64>,
    pub expires_at: Option<NaiveDateTime>,
    pub hide_totals: bool,
    pub multiple: bool,
    pub voters_count: Option<i64>,
    pub votes_count: i64,
}

#[derive(Clone, Debug, Default)]
pub struct PollChanges {
    pub options: Option<Vec<String>>,
    pub cached_tallies: Option<Vec<i64>>,
    pub expires_at: Option<Option<NaiveDateTime>>,
    pub hide_totals: Option<bool>,
    pub multiple: Option<bool>,
    pub voters_count: Option<Option<i64>>,
}

pub const COLUMNS: &str = "id, account_id, cached_tallies, created_at, expires_at, \
    hide_totals, last_fetched_at, lock_version, multiple, options, status_id, \
    updated_at, voters_count, votes_count";

fn normalize_options(options: Vec<String>) -> Vec<String> {
    options
        .into_iter()
        .map(|option| {
            option
                .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
                .to_owned()
        })
        .filter(|option| !is_blank(option))
        .collect()
}

pub const MODEL_NAME: &str = "poll";

use crate::app::lib::validation_error_formatter::Entry;

pub const OPTIONS_ATTRIBUTE: &str = "options";

pub const EXPIRES_AT_ATTRIBUTE: &str = "expires_at";

fn option_entry(error: crate::validators::poll_options::Error) -> Entry {
    use crate::validators::poll_options::{Error, MAX_OPTIONS, MAX_OPTION_CHARS};

    let entry = |key: &str| Entry::key(MODEL_NAME, OPTIONS_ATTRIBUTE, key);
    match error {
        Error::TooFewOptions => entry("polls.errors.too_few_options"),
        Error::TooManyOptions => {
            entry("polls.errors.too_many_options").with("max", MAX_OPTIONS.to_string())
        }
        Error::OverCharacterLimit => {
            entry("polls.errors.over_character_limit").with("max", MAX_OPTION_CHARS.to_string())
        }
        Error::DuplicateOptions => entry("polls.errors.duplicate_options"),
    }
}

fn expiration_entry(error: crate::validators::poll_expiration::Error) -> Entry {
    use crate::validators::poll_expiration::Error;

    let entry = |key: &str| Entry::key(MODEL_NAME, EXPIRES_AT_ATTRIBUTE, key);
    match error {
        Error::DurationTooLong => entry("polls.errors.duration_too_long"),
        Error::DurationTooShort => entry("polls.errors.duration_too_short"),
    }
}

fn options_blank() -> Entry {
    Entry::new(MODEL_NAME, OPTIONS_ATTRIBUTE, "blank")
}

/// `validates_with PollExpirationValidator, if: -> { local? && expires_at_changed? }`: a vote
/// updates the counts of a poll in its last five minutes without tripping the minimum duration.
fn validate_local(
    options: &[String],
    expires_at: Option<NaiveDateTime>,
    expires_at_changed: bool,
) -> AppResult<()> {
    use crate::validators::{poll_expiration, poll_options};
    let mut errors: Vec<Entry> = Vec::new();

    if options.is_empty() {
        errors.push(options_blank());
    }

    if expires_at.is_none() {
        errors.push(Entry::new(MODEL_NAME, EXPIRES_AT_ATTRIBUTE, "blank"));
    }

    for error in poll_options::validate(options) {
        errors.push(option_entry(error));
    }

    if let Some(expires_at) = expires_at.filter(|_| expires_at_changed) {
        for error in poll_expiration::validate(
            Some(expires_at.and_utc().timestamp()),
            Utc::now().timestamp(),
        ) {
            errors.push(expiration_entry(error));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

impl PollRow {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM polls WHERE id=$1"
        )))
        .bind(id)
        .fetch_one(pool)
        .await?)
    }

    pub fn decision(&self, remote: bool) -> Poll {
        Poll {
            account_id: self.account_id,
            options: self.options.clone(),
            cached_tallies: self.cached_tallies.clone(),
            votes_count: self.votes_count,
            voters_count: self.voters_count,
            hide_totals: self.hide_totals,
            multiple: self.multiple,
            remote,
            expires_at: self
                .expires_at
                .map(|time| time.and_utc().timestamp() as f64),
            created_at: self.created_at.and_utc().timestamp() as f64,
            last_fetched_at: self
                .last_fetched_at
                .map(|time| time.and_utc().timestamp() as f64),
        }
    }

    pub async fn find_optional(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM polls WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, mut new: NewPoll) -> AppResult<Self> {
        let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM accounts WHERE id=$1")
            .bind(new.account_id)
            .fetch_one(pool)
            .await?;
        if domain.is_none() {
            new.options = normalize_options(new.options);
            validate_local(&new.options, new.expires_at, true)?;
        } else if new.options.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                options_blank(),
            ]));
        }
        if !new.cached_tallies.is_empty() {
            new.votes_count = new.cached_tallies.iter().sum();
        }
        if new.cached_tallies.is_empty() {
            new.cached_tallies = vec![0; new.options.len()];
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO polls \
             (account_id,status_id,options,cached_tallies,expires_at,hide_totals,\
              multiple,voters_count,votes_count,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,now(),now()) RETURNING {COLUMNS}"
        )))
        .bind(new.account_id)
        .bind(new.status_id)
        .bind(new.options)
        .bind(new.cached_tallies)
        .bind(new.expires_at)
        .bind(new.hide_totals)
        .bind(new.multiple)
        .bind(new.voters_count)
        .bind(new.votes_count)
        .fetch_one(pool)
        .await?)
    }

    pub async fn is_local(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(
            sqlx::query_scalar::<_, Option<String>>("SELECT domain FROM accounts WHERE id=$1")
                .bind(self.account_id)
                .fetch_one(pool)
                .await?
                .is_none(),
        )
    }

    pub async fn is_remote(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(!self.is_local(pool).await?)
    }

    pub async fn voted(&self, pool: &PgPool, account_id: i64) -> AppResult<bool> {
        if account_id == self.account_id {
            return Ok(true);
        }
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM poll_votes WHERE poll_id=$1 AND account_id=$2)",
        )
        .bind(self.id)
        .bind(account_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn own_votes(&self, pool: &PgPool, account_id: i64) -> AppResult<Vec<i32>> {
        Ok(
            sqlx::query_scalar("SELECT choice FROM poll_votes WHERE poll_id=$1 AND account_id=$2")
                .bind(self.id)
                .bind(account_id)
                .fetch_all(pool)
                .await?,
        )
    }

    pub async fn voter_ids(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT poll_votes.account_id FROM poll_votes \
             JOIN accounts ON accounts.id=poll_votes.account_id \
             WHERE poll_votes.poll_id=$1 GROUP BY accounts.id, poll_votes.account_id",
        )
        .bind(self.id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn local_voter_ids(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT poll_votes.account_id FROM poll_votes \
             JOIN accounts ON accounts.id=poll_votes.account_id \
             WHERE poll_votes.poll_id=$1 AND accounts.domain IS NULL \
             GROUP BY accounts.id, poll_votes.account_id",
        )
        .bind(self.id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn emojis(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Vec<crate::models::custom_emoji::CustomEmojiRow>> {
        let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM accounts WHERE id=$1")
            .bind(self.account_id)
            .fetch_one(pool)
            .await?;
        crate::models::custom_emoji::CustomEmojiRow::from_text(
            pool,
            redis,
            &self.options.join(" "),
            domain.as_deref(),
        )
        .await
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        changes: PollChanges,
    ) -> AppResult<Self> {
        let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM accounts WHERE id=$1")
            .bind(self.account_id)
            .fetch_one(pool)
            .await?;
        let mut options = changes.options.unwrap_or_else(|| self.options.clone());
        let mut tallies = changes
            .cached_tallies
            .unwrap_or_else(|| self.cached_tallies.clone());
        let expires_at = changes.expires_at.unwrap_or(self.expires_at);
        if domain.is_none() {
            options = normalize_options(options);
            validate_local(&options, expires_at, expires_at != self.expires_at)?;
        }
        let votes_count = if tallies.is_empty() {
            self.votes_count
        } else {
            tallies.iter().sum()
        };
        if tallies.is_empty() {
            tallies = vec![0; options.len()];
        }
        let updated = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE polls SET options=$2,cached_tallies=$3,expires_at=$4,\
             hide_totals=$5,multiple=$6,voters_count=$7,votes_count=$8,\
             lock_version=lock_version+1,updated_at=now() \
             WHERE id=$1 AND lock_version=$9 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(options)
        .bind(tallies)
        .bind(expires_at)
        .bind(changes.hide_totals.unwrap_or(self.hide_totals))
        .bind(changes.multiple.unwrap_or(self.multiple))
        .bind(changes.voters_count.unwrap_or(self.voters_count))
        .bind(votes_count)
        .bind(self.lock_version)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::Validation("Stale poll".to_owned()))?;
        updated.reset_parent_cache(redis).await?;
        Ok(updated)
    }

    pub async fn reset_votes(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Self> {
        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM poll_votes WHERE poll_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        let tallies = vec![0_i64; self.options.len()];
        let updated = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE polls SET cached_tallies=$2,votes_count=0,voters_count=0,\
             lock_version=lock_version+1,updated_at=now() WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(tallies)
        .fetch_one(&mut *transaction)
        .await?;
        transaction.commit().await?;
        updated.reset_parent_cache(redis).await?;
        Ok(updated)
    }

    pub async fn reset_parent_cache(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        crate::config::cache::delete(redis, &format!("v3:statuses/{}", self.status_id)).await
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM notifications WHERE activity_type='Poll' AND activity_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM poll_votes WHERE poll_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM polls WHERE id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        self.reset_parent_cache(redis).await
    }
}
