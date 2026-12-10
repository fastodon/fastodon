use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str =
    "id, account_id, title, replies_policy, exclusive, created_at, updated_at";

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct List {
    pub id: i64,
    pub account_id: i64,
    pub title: String,
    #[serde(skip)]
    pub replies_policy: i32,
    pub exclusive: bool,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl List {
    pub fn replies_policy(&self) -> Option<RepliesPolicy> {
        RepliesPolicy::from_value(self.replies_policy)
    }

    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<List>> {
        let rows = sqlx::query_as::<_, List>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} \
             FROM lists WHERE account_id = $1"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn containing_account(
        pool: &PgPool,
        target_account_id: i64,
        owner_account_id: i64,
    ) -> AppResult<Vec<List>> {
        Ok(sqlx::query_as::<_, List>(
            "SELECT lists.id, lists.account_id, lists.title, lists.replies_policy, \
                    lists.exclusive, lists.created_at, lists.updated_at \
             FROM lists INNER JOIN list_accounts ON list_accounts.list_id = lists.id \
             WHERE list_accounts.account_id = $1 AND lists.account_id = $2",
        )
        .bind(target_account_id)
        .bind(owner_account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<List>> {
        Ok(sqlx::query_as::<_, List>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} \
             FROM lists WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_for_account(pool: &PgPool, account_id: i64, id: i64) -> AppResult<List> {
        sqlx::query_as::<_, List>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} \
             FROM lists WHERE id = $1 AND account_id = $2"
        )))
        .bind(id)
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        title: &str,
        replies_policy: RepliesPolicy,
        exclusive: bool,
    ) -> AppResult<List> {
        let owned = list_count_for_account(pool, account_id).await?;
        validate(Some(title), owned, true)?;

        let row = sqlx::query_as::<_, List>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO lists (account_id, title, replies_policy, exclusive, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, now(), now()) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(title)
        .bind(replies_policy.value())
        .bind(exclusive)
        .fetch_one(pool)
        .await?;
        Ok(row)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        title: Option<&str>,
        replies_policy: Option<RepliesPolicy>,
        exclusive: Option<bool>,
    ) -> AppResult<List> {
        if title.is_none() && replies_policy.is_none() && exclusive.is_none() {
            return Ok(self.clone());
        }

        let title = title.unwrap_or(&self.title);
        let replies_policy = replies_policy
            .or_else(|| self.replies_policy())
            .ok_or_else(|| {
                crate::app::lib::validation_error_formatter::validation(&[
                    crate::app::lib::validation_error_formatter::Entry::new(
                        MODEL_NAME,
                        "replies_policy",
                        "inclusion",
                    ),
                ])
            })?;
        let exclusive = exclusive.unwrap_or(self.exclusive);

        validate(Some(title), 0, false)?;

        let row = sqlx::query_as::<_, List>(sqlx::AssertSqlSafe(format!(
            "UPDATE lists SET title = $2, replies_policy = $3, exclusive = $4, updated_at = now() \
             WHERE id = $1 \
             RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(title)
        .bind(replies_policy.value())
        .bind(exclusive)
        .fetch_one(pool)
        .await?;
        Ok(row)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        let _: () = redis::cmd("DEL")
            .arg(format!("feed:list:{}", self.id))
            .query_async(redis)
            .await?;

        sqlx::query("DELETE FROM lists WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

async fn list_count_for_account(pool: &PgPool, account_id: i64) -> AppResult<i64> {
    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM lists WHERE account_id = $1")
        .bind(account_id)
        .fetch_one(pool)
        .await?;
    Ok(count)
}

fn validate(title: Option<&str>, owned_lists: i64, on_create: bool) -> AppResult<()> {
    use crate::app::lib::validation_error_formatter::Entry;

    let mut errors: Vec<Entry> = Vec::new();

    if on_create && account_lists_limit_exceeded(owned_lists) {
        errors.push(Entry::base_message(MODEL_NAME, "lists.errors.limit"));
    }

    for error in title_errors(title) {
        errors.push(match error {
            TitleError::Blank => Entry::new(MODEL_NAME, "title", "blank"),
            TitleError::TooLong => {
                Entry::new(MODEL_NAME, "title", "too_long").counting(TITLE_LENGTH_LIMIT as i64)
            }
        });
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

pub const MODEL_NAME: &str = "list";
pub const PER_ACCOUNT_LIMIT: i64 = 50;

pub const TITLE_LENGTH_LIMIT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepliesPolicy {
    List,
    Followed,
    None,
}

impl RepliesPolicy {
    pub const DEFAULT: Self = Self::List;

    pub fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Followed => "followed",
            Self::None => "none",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "list" => Some(Self::List),
            "followed" => Some(Self::Followed),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub fn value(self) -> i32 {
        match self {
            Self::List => 0,
            Self::Followed => 1,
            Self::None => 2,
        }
    }

    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::List),
            1 => Some(Self::Followed),
            2 => Some(Self::None),
            _ => None,
        }
    }

    pub fn show_list(self) -> bool {
        matches!(self, Self::List)
    }

    pub fn show_followed(self) -> bool {
        matches!(self, Self::Followed)
    }

    pub fn show_none(self) -> bool {
        matches!(self, Self::None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleError {
    Blank,
    TooLong,
}

pub fn title_errors(title: Option<&str>) -> Vec<TitleError> {
    let mut errors = Vec::new();

    let is_blank = title.is_none_or(is_blank);
    if is_blank {
        errors.push(TitleError::Blank);
    }

    let is_too_long = title.is_some_and(|title| title.chars().count() > TITLE_LENGTH_LIMIT);
    if is_too_long {
        errors.push(TitleError::TooLong);
    }

    errors
}

pub fn is_title_valid(title: Option<&str>) -> bool {
    title_errors(title).is_empty()
}

pub fn account_lists_limit_exceeded(owned_lists_count: i64) -> bool {
    owned_lists_count >= PER_ACCOUNT_LIMIT
}

pub async fn owned_with_list_account(
    pool: &PgPool,
    owner_account_id: i64,
    member_account_id: i64,
) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT lists.id FROM lists \
         INNER JOIN list_accounts ON list_accounts.list_id = lists.id \
         WHERE lists.account_id = $1 AND list_accounts.account_id = $2",
    )
    .bind(owner_account_id)
    .bind(member_account_id)
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_policy_round_trips_by_name_and_value() {
        for policy in [
            RepliesPolicy::List,
            RepliesPolicy::Followed,
            RepliesPolicy::None,
        ] {
            assert_eq!(RepliesPolicy::from_name(policy.name()), Some(policy));
            assert_eq!(RepliesPolicy::from_value(policy.value()), Some(policy));
        }
        assert_eq!(RepliesPolicy::List.value(), 0);
        assert_eq!(RepliesPolicy::Followed.value(), 1);
        assert_eq!(RepliesPolicy::None.value(), 2);
        assert_eq!(RepliesPolicy::DEFAULT, RepliesPolicy::List);
    }

    #[test]
    fn replies_policy_rejects_out_of_range_without_crashing() {
        assert_eq!(RepliesPolicy::from_value(-1), None);
        assert_eq!(RepliesPolicy::from_value(3), None);
        assert_eq!(RepliesPolicy::from_value(99), None);
        assert_eq!(RepliesPolicy::from_name("bogus"), None);
        assert_eq!(RepliesPolicy::from_name(""), None);
        assert_eq!(RepliesPolicy::from_name("List"), None);
    }

    #[test]
    fn show_predicates_match_the_prefix_true_only_for_their_own_variant() {
        assert!(RepliesPolicy::List.show_list());
        assert!(!RepliesPolicy::List.show_followed());
        assert!(!RepliesPolicy::List.show_none());

        assert!(RepliesPolicy::Followed.show_followed());
        assert!(!RepliesPolicy::Followed.show_list());
        assert!(!RepliesPolicy::Followed.show_none());

        assert!(RepliesPolicy::None.show_none());
        assert!(!RepliesPolicy::None.show_list());
        assert!(!RepliesPolicy::None.show_followed());
    }

    #[test]
    fn title_blank_cases() {
        assert_eq!(title_errors(None), vec![TitleError::Blank]);
        assert_eq!(title_errors(Some("")), vec![TitleError::Blank]);
        assert_eq!(title_errors(Some("   ")), vec![TitleError::Blank]);
        assert_eq!(title_errors(Some("\u{00A0}")), vec![TitleError::Blank]);
        assert!(!is_title_valid(None));
    }

    #[test]
    fn title_length_boundary_is_codepoints() {
        assert!(is_title_valid(Some(&"a".repeat(256))));
        assert_eq!(
            title_errors(Some(&"a".repeat(257))),
            vec![TitleError::TooLong]
        );
    }

    #[test]
    fn title_length_counts_codepoints_not_grapheme_clusters() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        assert_eq!(family.chars().count(), 7);
        let too_long = family.repeat(37);
        assert_eq!(too_long.chars().count(), 259);
        assert_eq!(title_errors(Some(&too_long)), vec![TitleError::TooLong]);

        let within = family.repeat(36);
        assert_eq!(within.chars().count(), 252);
        assert!(is_title_valid(Some(&within)));
    }

    #[test]
    fn title_can_fail_both_presence_and_length_at_once() {
        let title = " ".repeat(257);
        assert_eq!(
            title_errors(Some(&title)),
            vec![TitleError::Blank, TitleError::TooLong]
        );
        assert!(!is_title_valid(Some(&title)));
    }

    #[test]
    fn account_lists_limit() {
        assert!(!account_lists_limit_exceeded(0));
        assert!(!account_lists_limit_exceeded(49));
        assert!(account_lists_limit_exceeded(50));
        assert!(account_lists_limit_exceeded(51));
    }
}
