use chrono::{DateTime, Utc};
use redis::AsyncCommands;
use sqlx::PgPool;
use unicode_normalization::UnicodeNormalization;

use crate::config::Routes;
use crate::error::AppError;
use crate::models::account;
use crate::models::report::{Category, NewReport, Report};
use crate::vendor::ruby_string;

pub const ACCOUNT_AGE_EXEMPTION_SECS: i64 = 7 * 24 * 60 * 60;

pub const SPAMMY_TEXTS_KEY: &str = "antispam:spammy_texts";

pub const ALL_TIME_SPAMMY_TEXTS_KEY: &str = "antispam:all_time_spammy_texts";

pub const REPORT_COMMENT: &str = "Account automatically reported for posting a banned URL";

pub fn status_text(text: &str) -> String {
    let nfkc: String = text.nfkc().collect();
    ruby_string::downcase(&nfkc)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mention {
    pub account_id: i64,
    pub silent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRef {
    pub account_id: i64,
    pub is_reply: bool,
    pub in_reply_to_account_id: Option<i64>,
    pub reblog: Option<Box<ThreadRef>>,
}

impl ThreadRef {
    fn dereferenced(&self) -> &ThreadRef {
        self.reblog.as_deref().unwrap_or(self)
    }
}

#[derive(Debug, Clone, Default)]
pub struct PreflightStatus {
    pub text: String,
    pub account_id: i64,
    pub account_created_at: Option<DateTime<Utc>>,
    pub thread: Option<ThreadRef>,
    pub mentions: Vec<Mention>,
    pub id: Option<i64>,
    pub created_at: Option<DateTime<Utc>>,
    pub in_reply_to_account_id: Option<i64>,
    pub destroyed: bool,
}

#[derive(Debug, Clone)]
pub struct DummyStatus(PreflightStatus);

impl DummyStatus {
    pub fn status(&self) -> &PreflightStatus {
        &self.0
    }

    pub fn active_mentions(&self) -> Vec<Mention> {
        self.0
            .mentions
            .iter()
            .copied()
            .filter(|mention| !mention.silent)
            .collect()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("status silently dropped as spam")]
    SilentlyDrop(Box<DummyStatus>),

    #[error(transparent)]
    App(#[from] AppError),
}

impl From<redis::RedisError> for Error {
    fn from(error: redis::RedisError) -> Self {
        Self::App(AppError::Redis(error))
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::App(AppError::Db(error))
    }
}

fn matches_any(status_text: &str, spammy: &[String]) -> bool {
    spammy
        .iter()
        .any(|needle| status_text.contains(needle.as_str()))
}

pub fn account_recent(account_created_at_secs: i64, now_secs: i64) -> bool {
    account_created_at_secs >= now_secs - ACCOUNT_AGE_EXEMPTION_SECS
}

pub fn reply_to_account_id(status: &PreflightStatus) -> Option<i64> {
    let thread = status.thread.as_ref()?.dereferenced();
    if thread.account_id == status.account_id && thread.is_reply {
        thread.in_reply_to_account_id
    } else {
        Some(thread.account_id)
    }
}

#[derive(Debug, Clone)]
pub struct Antispam {
    status: PreflightStatus,
}

impl Antispam {
    pub fn new(status: PreflightStatus) -> Self {
        Self { status }
    }

    pub async fn local_preflight_check(
        self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        routes: &Routes,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        if !self.considered_spam(pool, redis, now).await? {
            return Ok(());
        }

        self.report_if_needed(pool, redis, routes).await?;

        Err(Error::SilentlyDrop(Box::new(silently_drop(
            self.status,
            now,
        ))))
    }

    pub async fn considered_spam(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<bool, Error> {
        let suspicious =
            self.all_time_suspicious(redis).await? || self.recent_suspicious(redis, now).await?;

        if !suspicious {
            return Ok(false);
        }

        self.suspicious_reply_or_mention(pool).await
    }

    pub async fn all_time_suspicious(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> Result<bool, Error> {
        let spammy: Vec<String> = redis.smembers(ALL_TIME_SPAMMY_TEXTS_KEY).await?;
        Ok(matches_any(&status_text(&self.status.text), &spammy))
    }

    pub async fn recent_suspicious(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<bool, Error> {
        if !self.account_recent(now) {
            return Ok(false);
        }
        let spammy: Vec<String> = redis.smembers(SPAMMY_TEXTS_KEY).await?;
        Ok(matches_any(&status_text(&self.status.text), &spammy))
    }

    fn account_recent(&self, now: DateTime<Utc>) -> bool {
        self.status
            .account_created_at
            .is_some_and(|created_at| account_recent(created_at.timestamp(), now.timestamp()))
    }

    pub async fn suspicious_reply_or_mention(&self, pool: &PgPool) -> Result<bool, Error> {
        let mut account_ids: Vec<i64> = Vec::with_capacity(self.status.mentions.len() + 1);
        account_ids.extend(reply_to_account_id(&self.status));
        account_ids.extend(
            self.status
                .mentions
                .iter()
                .map(|mention| mention.account_id),
        );
        let mut seen = std::collections::HashSet::new();
        account_ids.retain(|id| seen.insert(*id));

        let (exists,): (bool,) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM follows \
             WHERE account_id = ANY($1) AND target_account_id = $2)",
        )
        .bind(&account_ids)
        .bind(self.status.account_id)
        .fetch_one(pool)
        .await?;

        Ok(!exists)
    }

    async fn report_if_needed(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        routes: &Routes,
    ) -> Result<(), Error> {
        let representative = account::representative(pool).await?;

        let (exists,): (bool,) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM reports \
             WHERE account_id = $1 AND target_account_id = $2 AND action_taken_at IS NULL)",
        )
        .bind(representative.id)
        .bind(self.status.account_id)
        .fetch_one(pool)
        .await?;
        if exists {
            return Ok(());
        }

        Report::create(
            pool,
            redis,
            NewReport {
                account_id: representative.id,
                target_account_id: self.status.account_id,
                application_id: None,
                category: Category::Spam,
                comment: REPORT_COMMENT.to_owned(),
                is_local: representative.is_local(),
                rule_ids: None,
                status_ids: Vec::new(),
                forwarded: None,
                uri: None,
            },
            &routes.root_url(),
        )
        .await?;

        Ok(())
    }
}

fn silently_drop(mut status: PreflightStatus, now: DateTime<Utc>) -> DummyStatus {
    status.created_at = Some(now);
    status.id = Some(crate::support::snowflake::id_at_seconds_random(
        now.timestamp(),
    ));
    status.in_reply_to_account_id = status.thread.as_ref().map(|thread| thread.account_id);
    status.destroyed = true;
    DummyStatus(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(account_id: i64) -> ThreadRef {
        ThreadRef {
            account_id,
            is_reply: false,
            in_reply_to_account_id: None,
            reblog: None,
        }
    }

    #[test]
    fn status_text_normalizes_then_downcases() {
        assert_eq!(
            status_text("I use https://𝐛𝐚𝐧𝐧𝐞𝐝.𝐞𝐱𝐚𝐦𝐩𝐥𝐞 X"),
            "i use https://banned.example x"
        );
    }

    #[test]
    fn account_recent_boundary_is_inclusive() {
        let now = 1_000_000_000;
        assert!(account_recent(now - ACCOUNT_AGE_EXEMPTION_SECS, now));
        assert!(!account_recent(now - ACCOUNT_AGE_EXEMPTION_SECS - 1, now));
    }

    #[test]
    fn matches_any_is_substring_containment() {
        let spammy = vec!["banned.example".to_owned()];
        assert!(matches_any("go to banned.example now", &spammy));
        assert!(!matches_any("go to allowed.example now", &spammy));
        assert!(!matches_any(
            "banned.example",
            &["BANNED.EXAMPLE".to_owned()]
        ));
    }

    #[test]
    fn reply_target_without_a_thread_is_none() {
        let status = PreflightStatus {
            account_id: 1,
            ..Default::default()
        };
        assert_eq!(reply_to_account_id(&status), None);
    }

    #[test]
    fn reply_target_is_the_thread_author() {
        let status = PreflightStatus {
            account_id: 1,
            thread: Some(thread(7)),
            ..Default::default()
        };
        assert_eq!(reply_to_account_id(&status), Some(7));
    }

    #[test]
    fn self_reply_carries_the_grandparent_author_over() {
        let status = PreflightStatus {
            account_id: 1,
            thread: Some(ThreadRef {
                account_id: 1,
                is_reply: true,
                in_reply_to_account_id: Some(9),
                reblog: None,
            }),
            ..Default::default()
        };
        assert_eq!(reply_to_account_id(&status), Some(9));

        let status = PreflightStatus {
            account_id: 1,
            thread: Some(ThreadRef {
                account_id: 2,
                is_reply: true,
                in_reply_to_account_id: Some(9),
                reblog: None,
            }),
            ..Default::default()
        };
        assert_eq!(reply_to_account_id(&status), Some(2));

        let status = PreflightStatus {
            account_id: 1,
            thread: Some(thread(1)),
            ..Default::default()
        };
        assert_eq!(reply_to_account_id(&status), Some(1));
    }

    #[test]
    fn a_reblogged_thread_is_dereferenced_first() {
        let status = PreflightStatus {
            account_id: 1,
            thread: Some(ThreadRef {
                account_id: 5,
                is_reply: false,
                in_reply_to_account_id: None,
                reblog: Some(Box::new(thread(6))),
            }),
            ..Default::default()
        };
        assert_eq!(reply_to_account_id(&status), Some(6));
    }

    #[test]
    fn dummy_status_drops_silent_mentions() {
        let status = PreflightStatus {
            account_id: 1,
            mentions: vec![
                Mention {
                    account_id: 2,
                    silent: false,
                },
                Mention {
                    account_id: 3,
                    silent: true,
                },
            ],
            ..Default::default()
        };
        let dummy = silently_drop(status, DateTime::from_timestamp(1_700_000_000, 0).unwrap());
        assert_eq!(
            dummy.active_mentions(),
            vec![Mention {
                account_id: 2,
                silent: false
            }]
        );
    }

    #[test]
    fn silently_drop_stamps_the_status() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let status = PreflightStatus {
            account_id: 1,
            thread: Some(ThreadRef {
                account_id: 2,
                is_reply: true,
                in_reply_to_account_id: Some(9),
                reblog: None,
            }),
            ..Default::default()
        };
        let dummy = silently_drop(status, now);
        let dropped = dummy.status();
        assert_eq!(dropped.created_at, Some(now));
        assert!(dropped.destroyed);
        assert_eq!(dropped.in_reply_to_account_id, Some(2));
        assert_eq!(
            crate::support::snowflake::to_time_seconds(dropped.id.unwrap()),
            now.timestamp()
        );
    }
}
