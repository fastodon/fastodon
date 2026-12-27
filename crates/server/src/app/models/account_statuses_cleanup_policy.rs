use crate::support::snowflake;

pub const ALLOWED_MIN_STATUS_AGE: [i64; 8] = [
    604_800, 1_209_600, 2_629_746, 5_259_492, 7_889_238, 15_778_476, 31_556_952, 63_113_904,
];

pub const EXCEPTION_BOOLS: [&str; 6] = [
    "keep_direct",
    "keep_pinned",
    "keep_polls",
    "keep_media",
    "keep_self_fav",
    "keep_self_bookmark",
];

pub const EXCEPTION_THRESHOLDS: [&str; 2] = ["min_favs", "min_reblogs"];

pub const EARLY_SEARCH_CUTOFF: i64 = 5_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupPolicy {
    pub account_id: i64,
    pub enabled: bool,
    pub min_status_age: i64,
    pub min_favs: Option<i32>,
    pub min_reblogs: Option<i32>,
    pub keep_direct: bool,
    pub keep_pinned: bool,
    pub keep_polls: bool,
    pub keep_media: bool,
    pub keep_self_fav: bool,
    pub keep_self_bookmark: bool,
}

impl Default for CleanupPolicy {
    fn default() -> Self {
        Self {
            account_id: 0,
            enabled: true,
            min_status_age: 1_209_600,
            min_favs: None,
            min_reblogs: None,
            keep_direct: true,
            keep_pinned: true,
            keep_polls: false,
            keep_media: false,
            keep_self_fav: true,
            keep_self_bookmark: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    MinStatusAgeNotAllowed,
    MinFavsTooSmall,
    MinReblogsTooSmall,
    AccountNotLocal,
}

impl CleanupPolicy {
    /// Assigns the attributes `changes` sets.
    pub fn apply(&mut self, changes: &CleanupPolicyChanges) {
        if let Some(value) = changes.enabled {
            self.enabled = value;
        }
        if let Some(value) = changes.keep_direct {
            self.keep_direct = value;
        }
        if let Some(value) = changes.keep_media {
            self.keep_media = value;
        }
        if let Some(value) = changes.keep_pinned {
            self.keep_pinned = value;
        }
        if let Some(value) = changes.keep_polls {
            self.keep_polls = value;
        }
        if let Some(value) = changes.keep_self_bookmark {
            self.keep_self_bookmark = value;
        }
        if let Some(value) = changes.keep_self_fav {
            self.keep_self_fav = value;
        }
        if let Some(value) = changes.min_favs {
            self.min_favs = value;
        }
        if let Some(value) = changes.min_reblogs {
            self.min_reblogs = value;
        }
        if let Some(value) = changes.min_status_age {
            self.min_status_age = i64::from(value);
        }
    }

    pub fn cutoff_max_id(&self, now: i64, max_id: Option<i64>) -> i64 {
        let snowflake_id = snowflake::id_at_seconds(now - self.min_status_age);

        match max_id {
            Some(supplied) if supplied < snowflake_id => supplied,
            _ => snowflake_id,
        }
    }

    pub fn validate(&self, account_is_local: bool) -> Vec<Error> {
        let mut errors = Vec::new();

        if !ALLOWED_MIN_STATUS_AGE.contains(&self.min_status_age) {
            errors.push(Error::MinStatusAgeNotAllowed);
        }

        if self.min_favs.is_some_and(|value| value < 1) {
            errors.push(Error::MinFavsTooSmall);
        }

        if self.min_reblogs.is_some_and(|value| value < 1) {
            errors.push(Error::MinReblogsTooSmall);
        }

        if !account_is_local {
            errors.push(Error::AccountNotLocal);
        }

        errors
    }

    pub fn invalidate_last_inspected(
        &self,
        last_inspected: Option<i64>,
        status_id: i64,
        status_account_id: i64,
        action: Action,
    ) -> Option<i64> {
        let last_value = last_inspected?;

        if status_id > last_value || status_account_id != self.account_id {
            return None;
        }

        let relevant = match action {
            Action::Unbookmark => self.keep_self_bookmark,
            Action::Unfav => self.keep_self_fav,
            Action::Unpin => self.keep_pinned,
            Action::Other => true,
        };

        relevant.then_some(status_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Unbookmark,
    Unfav,
    Unpin,
    Other,
}

impl Action {
    pub fn from_name(name: &str) -> Self {
        match name {
            "unbookmark" => Self::Unbookmark,
            "unfav" => Self::Unfav,
            "unpin" => Self::Unpin,
            _ => Self::Other,
        }
    }
}

pub type BoolChange = Option<(bool, bool)>;
pub type ThresholdChange = Option<(Option<i32>, Option<i32>)>;

pub fn requires_cache_reset(bools: &[BoolChange], thresholds: &[ThresholdChange]) -> bool {
    let widened_bool = bools.iter().flatten().any(|&(old, new)| old && !new);

    let widened_threshold = thresholds
        .iter()
        .flatten()
        .any(|&(old, new)| old.is_some() && new.is_none_or(|new| old.is_some_and(|old| new > old)));

    widened_bool || widened_threshold
}

use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::AppResult;

pub const LAST_INSPECTED_TTL_SECS: i64 = 2 * 7 * 24 * 60 * 60;

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct CleanupPolicyRow {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub enabled: bool,
    pub keep_direct: bool,
    pub keep_media: bool,
    pub keep_pinned: bool,
    pub keep_polls: bool,
    pub keep_self_bookmark: bool,
    pub keep_self_fav: bool,
    pub min_favs: Option<i32>,
    pub min_reblogs: Option<i32>,
    pub min_status_age: i32,
    pub updated_at: NaiveDateTime,
}

const COLUMNS: &str = "id, account_id, created_at, enabled, keep_direct, \
    keep_media, keep_pinned, keep_polls, keep_self_bookmark, keep_self_fav, \
    min_favs, min_reblogs, min_status_age, updated_at";

#[derive(Debug, Clone, Default)]
pub struct CleanupPolicyChanges {
    pub enabled: Option<bool>,
    pub keep_direct: Option<bool>,
    pub keep_media: Option<bool>,
    pub keep_pinned: Option<bool>,
    pub keep_polls: Option<bool>,
    pub keep_self_bookmark: Option<bool>,
    pub keep_self_fav: Option<bool>,
    pub min_favs: Option<Option<i32>>,
    pub min_reblogs: Option<Option<i32>>,
    pub min_status_age: Option<i32>,
}

impl CleanupPolicyRow {
    pub fn decision(&self) -> CleanupPolicy {
        CleanupPolicy {
            account_id: self.account_id,
            enabled: self.enabled,
            min_status_age: i64::from(self.min_status_age),
            min_favs: self.min_favs,
            min_reblogs: self.min_reblogs,
            keep_direct: self.keep_direct,
            keep_pinned: self.keep_pinned,
            keep_polls: self.keep_polls,
            keep_media: self.keep_media,
            keep_self_fav: self.keep_self_fav,
            keep_self_bookmark: self.keep_self_bookmark,
        }
    }

    pub fn redis_key(&self) -> String {
        format!("account_cleanup:{}", self.account_id)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(
            pool,
            "account_statuses_cleanup_policies",
            COLUMNS,
            id,
        )
        .await
    }

    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_statuses_cleanup_policies \
             WHERE account_id = $1"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        mut policy: CleanupPolicy,
    ) -> AppResult<Self> {
        let account_is_local: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id = $1 AND domain IS NULL)",
        )
        .bind(policy.account_id)
        .fetch_one(pool)
        .await?;
        validate_persisted(&policy, account_is_local)?;

        let defaults = CleanupPolicy {
            account_id: policy.account_id,
            ..CleanupPolicy::default()
        };
        if reset_between(&defaults, &policy) {
            let _: usize = redis
                .del(format!("account_cleanup:{}", policy.account_id))
                .await?;
        }

        policy.min_status_age =
            i64::from(i32::try_from(policy.min_status_age).expect("allowed age fits i32"));
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_statuses_cleanup_policies (\
                account_id, enabled, keep_direct, keep_media, keep_pinned, keep_polls, \
                keep_self_bookmark, keep_self_fav, min_favs, min_reblogs, min_status_age, \
                created_at, updated_at\
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,now(),now()) \
             RETURNING {COLUMNS}"
        )))
        .bind(policy.account_id)
        .bind(policy.enabled)
        .bind(policy.keep_direct)
        .bind(policy.keep_media)
        .bind(policy.keep_pinned)
        .bind(policy.keep_polls)
        .bind(policy.keep_self_bookmark)
        .bind(policy.keep_self_fav)
        .bind(policy.min_favs)
        .bind(policy.min_reblogs)
        .bind(policy.min_status_age as i32)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        changes: CleanupPolicyChanges,
    ) -> AppResult<Self> {
        let old = self.decision();
        let mut next = old.clone();
        next.apply(&changes);

        let account_is_local: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id = $1 AND domain IS NULL)",
        )
        .bind(self.account_id)
        .fetch_one(pool)
        .await?;
        validate_persisted(&next, account_is_local)?;
        if reset_between(&old, &next) {
            let _: usize = redis.del(self.redis_key()).await?;
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE account_statuses_cleanup_policies SET \
                enabled=$2, keep_direct=$3, keep_media=$4, keep_pinned=$5, \
                keep_polls=$6, keep_self_bookmark=$7, keep_self_fav=$8, \
                min_favs=$9, min_reblogs=$10, min_status_age=$11, updated_at=now() \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(next.enabled)
        .bind(next.keep_direct)
        .bind(next.keep_media)
        .bind(next.keep_pinned)
        .bind(next.keep_polls)
        .bind(next.keep_self_bookmark)
        .bind(next.keep_self_fav)
        .bind(next.min_favs)
        .bind(next.min_reblogs)
        .bind(next.min_status_age as i32)
        .fetch_one(pool)
        .await?)
    }

    pub async fn last_inspected(&self, redis: &mut ConnectionManager) -> AppResult<Option<i64>> {
        let value: Option<String> = redis.get(self.redis_key()).await?;
        Ok(value.and_then(|value| crate::vendor::ruby_coerce::to_i(&value).into()))
    }

    pub async fn record_last_inspected(
        &self,
        redis: &mut ConnectionManager,
        last_id: i64,
    ) -> AppResult<()> {
        let _: () = redis
            .set_ex(
                self.redis_key(),
                last_id,
                u64::try_from(LAST_INSPECTED_TTL_SECS).unwrap(),
            )
            .await?;
        Ok(())
    }

    pub async fn invalidate_last_inspected_runtime(
        &self,
        redis: &mut ConnectionManager,
        status_id: i64,
        status_account_id: i64,
        action: Action,
    ) -> AppResult<()> {
        let last = self.last_inspected(redis).await?;
        if let Some(value) =
            self.decision()
                .invalidate_last_inspected(last, status_id, status_account_id, action)
        {
            self.record_last_inspected(redis, value).await?;
        }
        Ok(())
    }

    /// `invalidate_cleanup_info` of `Bookmark`, `Favourite` and `StatusPin`:
    /// `return unless status&.account_id == account_id && account.local?`, then
    /// `account.statuses_cleanup_policy&.invalidate_last_inspected(status, action)`.
    pub async fn invalidate_cleanup_info(
        pool: &sqlx::PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        status: Option<&crate::models::status::StatusRow>,
        action: Action,
    ) -> AppResult<()> {
        let Some(status) = status.filter(|status| status.account_id == account_id) else {
            return Ok(());
        };
        if !crate::models::account::find(pool, account_id)
            .await?
            .is_local()
        {
            return Ok(());
        }
        let Some(policy) = Self::for_account(pool, account_id)
            .await?
            .into_iter()
            .next()
        else {
            return Ok(());
        };
        policy
            .invalidate_last_inspected_runtime(redis, status.id, status.account_id, action)
            .await
    }

    pub async fn compute_cutoff_id(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        now: i64,
    ) -> AppResult<Option<i64>> {
        let last = self.last_inspected(redis).await?.unwrap_or(0);
        let max_id = snowflake::id_at_seconds(now - i64::from(self.min_status_age));
        Ok(sqlx::query_scalar(
            "SELECT MAX(id) FROM (\
                SELECT id FROM statuses \
                WHERE account_id = $1 AND deleted_at IS NULL AND id >= $2 AND id <= $3 \
                ORDER BY id ASC LIMIT $4\
             ) candidates",
        )
        .bind(self.account_id)
        .bind(last)
        .bind(max_id)
        .bind(EARLY_SEARCH_CUTOFF)
        .fetch_one(pool)
        .await?)
    }

    pub async fn status_ids_to_delete(
        &self,
        pool: &PgPool,
        now: i64,
        limit: i64,
        max_id: Option<i64>,
        min_id: Option<i64>,
    ) -> AppResult<Vec<i64>> {
        let max_id = self.decision().cutoff_max_id(now, max_id);
        Ok(sqlx::query_scalar(
            "SELECT s.id FROM statuses s \
             LEFT JOIN status_stats stats ON stats.status_id = s.id \
             WHERE s.account_id = $1 \
               AND s.deleted_at IS NULL \
               AND s.id <= $2 \
               AND ($3::bigint IS NULL OR s.id >= $3) \
               AND ($4::integer IS NULL OR COALESCE(stats.favourites_count, 0) < $4) \
               AND ($5::integer IS NULL OR COALESCE(stats.reblogs_count, 0) < $5) \
               AND (NOT $6 OR s.visibility <> 3) \
               AND (NOT $7 OR NOT EXISTS (\
                    SELECT 1 FROM status_pins p \
                    WHERE p.account_id = s.account_id AND p.status_id = s.id)) \
               AND (NOT $8 OR s.poll_id IS NULL) \
               AND (NOT $9 OR NOT EXISTS (\
                    SELECT 1 FROM media_attachments m WHERE m.status_id = s.id)) \
               AND (NOT $10 OR NOT EXISTS (\
                    SELECT 1 FROM favourites f \
                    WHERE f.account_id = s.account_id AND f.status_id = s.id)) \
               AND (NOT $11 OR NOT EXISTS (\
                    SELECT 1 FROM bookmarks b \
                    WHERE b.account_id = s.account_id AND b.status_id = s.id)) \
             ORDER BY s.id ASC LIMIT $12",
        )
        .bind(self.account_id)
        .bind(max_id)
        .bind(min_id)
        .bind(self.min_favs)
        .bind(self.min_reblogs)
        .bind(self.keep_direct)
        .bind(self.keep_pinned)
        .bind(self.keep_polls)
        .bind(self.keep_media)
        .bind(self.keep_self_fav)
        .bind(self.keep_self_bookmark)
        .bind(limit)
        .fetch_all(pool)
        .await?)
    }
}

fn reset_between(old: &CleanupPolicy, new: &CleanupPolicy) -> bool {
    let bools = [
        (old.keep_direct != new.keep_direct).then_some((old.keep_direct, new.keep_direct)),
        (old.keep_pinned != new.keep_pinned).then_some((old.keep_pinned, new.keep_pinned)),
        (old.keep_polls != new.keep_polls).then_some((old.keep_polls, new.keep_polls)),
        (old.keep_media != new.keep_media).then_some((old.keep_media, new.keep_media)),
        (old.keep_self_fav != new.keep_self_fav).then_some((old.keep_self_fav, new.keep_self_fav)),
        (old.keep_self_bookmark != new.keep_self_bookmark)
            .then_some((old.keep_self_bookmark, new.keep_self_bookmark)),
    ];
    let thresholds = [
        (old.min_favs != new.min_favs).then_some((old.min_favs, new.min_favs)),
        (old.min_reblogs != new.min_reblogs).then_some((old.min_reblogs, new.min_reblogs)),
    ];
    requires_cache_reset(&bools, &thresholds)
}

pub const MODEL_NAME: &str = "account_statuses_cleanup_policy";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::MinStatusAgeNotAllowed => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "min_status_age",
                    "inclusion",
                )
            }
            Self::MinFavsTooSmall => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "min_favs",
                "greater_than_or_equal_to",
            )
            .with("count", "1"),
            Self::MinReblogsTooSmall => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "min_reblogs",
                "greater_than_or_equal_to",
            )
            .with("count", "1"),
            Self::AccountNotLocal => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "account", "invalid",
            ),
        }
    }
}

fn validate_persisted(policy: &CleanupPolicy, account_is_local: bool) -> AppResult<()> {
    let errors: Vec<crate::app::lib::validation_error_formatter::Entry> = policy
        .validate(account_is_local)
        .into_iter()
        .map(Error::entry)
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::record_invalid(
            &errors,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cutoff_takes_the_smaller_bound() {
        let policy = CleanupPolicy {
            min_status_age: 604_800,
            ..CleanupPolicy::default()
        };
        let now = 1_700_000_000;
        let snowflake = snowflake::id_at_seconds(now - 604_800);

        assert_eq!(policy.cutoff_max_id(now, None), snowflake);
        assert_eq!(policy.cutoff_max_id(now, Some(snowflake + 1)), snowflake);
        assert_eq!(policy.cutoff_max_id(now, Some(10)), 10);
    }

    #[test]
    fn validation_matches_the_columns() {
        let ok = CleanupPolicy::default();
        assert!(ok.validate(true).is_empty());
        assert_eq!(ok.validate(false), [Error::AccountNotLocal]);

        let bad_age = CleanupPolicy {
            min_status_age: 86_400,
            ..CleanupPolicy::default()
        };
        assert_eq!(bad_age.validate(true), [Error::MinStatusAgeNotAllowed]);

        let zero = CleanupPolicy {
            min_favs: Some(0),
            ..CleanupPolicy::default()
        };
        assert_eq!(zero.validate(true), [Error::MinFavsTooSmall]);

        assert!(CleanupPolicy::default().validate(true).is_empty());
    }

    #[test]
    fn an_unrecognised_action_always_records() {
        let policy = CleanupPolicy {
            account_id: 7,
            keep_self_fav: false,
            keep_self_bookmark: false,
            keep_pinned: false,
            ..CleanupPolicy::default()
        };

        assert_eq!(
            policy.invalidate_last_inspected(Some(200), 100, 7, Action::Other),
            Some(100)
        );
        assert_eq!(
            policy.invalidate_last_inspected(Some(200), 100, 7, Action::Unfav),
            None
        );
    }

    #[test]
    fn invalidation_guards_come_first() {
        let policy = CleanupPolicy {
            account_id: 7,
            ..CleanupPolicy::default()
        };

        assert_eq!(
            policy.invalidate_last_inspected(None, 100, 7, Action::Unfav),
            None
        );
        assert_eq!(
            policy.invalidate_last_inspected(Some(200), 300, 7, Action::Unfav),
            None
        );
        assert_eq!(
            policy.invalidate_last_inspected(Some(200), 100, 8, Action::Unfav),
            None
        );
    }

    #[test]
    fn only_a_widened_policy_resets_the_cache() {
        assert!(requires_cache_reset(&[Some((true, false))], &[]));
        assert!(!requires_cache_reset(&[Some((false, true))], &[]));
        assert!(!requires_cache_reset(&[Some((true, true))], &[]));
        assert!(!requires_cache_reset(&[None], &[]));

        assert!(requires_cache_reset(&[], &[Some((Some(1), Some(2)))]));
        assert!(requires_cache_reset(&[], &[Some((Some(1), None))]));
        assert!(!requires_cache_reset(&[], &[Some((Some(2), Some(1)))]));
        assert!(!requires_cache_reset(&[], &[Some((None, Some(1)))]));
        assert!(!requires_cache_reset(&[], &[Some((None, None))]));
        assert!(!requires_cache_reset(&[], &[Some((Some(1), Some(1)))]));
    }
}
