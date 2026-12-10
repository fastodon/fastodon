use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

pub const MODEL_NAME: &str = "account_warning";

pub const APPEAL_WINDOW_SECONDS: i64 = 20 * 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Disable,
    MarkStatusesAsSensitive,
    DeleteStatuses,
    Sensitive,
    Silence,
    Suspend,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::None => "none",
            Action::Disable => "disable",
            Action::MarkStatusesAsSensitive => "mark_statuses_as_sensitive",
            Action::DeleteStatuses => "delete_statuses",
            Action::Sensitive => "sensitive",
            Action::Silence => "silence",
            Action::Suspend => "suspend",
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            Action::None => 0,
            Action::Disable => 1_000,
            Action::MarkStatusesAsSensitive => 1_250,
            Action::DeleteStatuses => 1_500,
            Action::Sensitive => 2_000,
            Action::Silence => 3_000,
            Action::Suspend => 4_000,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        Some(match value {
            0 => Action::None,
            1_000 => Action::Disable,
            1_250 => Action::MarkStatusesAsSensitive,
            1_500 => Action::DeleteStatuses,
            2_000 => Action::Sensitive,
            3_000 => Action::Silence,
            4_000 => Action::Suspend,
            _ => return None,
        })
    }
}

pub fn normalize_text(text: Option<&str>) -> String {
    text.unwrap_or("").to_owned()
}

pub fn overruled(overruled_at: Option<i64>) -> bool {
    overruled_at.is_some()
}

pub fn appeal_eligible(created_at: i64, now: i64) -> bool {
    created_at >= now - APPEAL_WINDOW_SECONDS
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AccountWarning {
    pub id: i64,
    pub account_id: Option<i64>,
    pub action: i32,
    pub overruled_at: Option<NaiveDateTime>,
    pub report_id: Option<i64>,
    pub status_ids: Option<Vec<String>>,
    pub target_account_id: Option<i64>,
    pub text: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    /// Whether the warning e-mail cites the report's category and rules.
    pub include_rule_violations: bool,
}

const COLUMNS: &str = "id, account_id, action, overruled_at, report_id, status_ids, \
                       target_account_id, text, created_at, updated_at, include_rule_violations";

impl AccountWarning {
    pub fn action(&self) -> Option<Action> {
        Action::from_i32(self.action)
    }

    pub fn is_overruled(&self) -> bool {
        self.overruled_at.is_some()
    }
    pub fn is_appeal_eligible(&self, now: i64) -> bool {
        appeal_eligible(self.created_at.and_utc().timestamp(), now)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<AccountWarning>> {
        Ok(
            sqlx::query_as::<_, AccountWarning>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM account_warnings WHERE id = $1"
            )))
            .bind(id)
            .fetch_optional(pool)
            .await?,
        )
    }

    pub async fn create(
        pool: &PgPool,
        account_id: Option<i64>,
        target_account_id: i64,
        action: Action,
        text: Option<&str>,
        status_ids: &[String],
        report_id: Option<i64>,
        include_rule_violations: bool,
    ) -> AppResult<AccountWarning> {
        let row = sqlx::query_as::<_, AccountWarning>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_warnings \
                (account_id, target_account_id, action, text, status_ids, report_id, \
                 include_rule_violations, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, now(), now()) RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .bind(action.as_i32())
        .bind(normalize_text(text))
        .bind(status_ids)
        .bind(report_id)
        .bind(include_rule_violations)
        .fetch_one(pool)
        .await?;
        Ok(row)
    }

    pub async fn latest(pool: &PgPool, target_account_id: i64) -> AppResult<Vec<AccountWarning>> {
        Ok(
            sqlx::query_as::<_, AccountWarning>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_warnings WHERE target_account_id = $1 ORDER BY id DESC"
        )))
            .bind(target_account_id)
            .fetch_all(pool)
            .await?,
        )
    }

    pub async fn custom(pool: &PgPool, target_account_id: i64) -> AppResult<Vec<AccountWarning>> {
        Ok(
            sqlx::query_as::<_, AccountWarning>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_warnings WHERE target_account_id = $1 AND text <> '' \
             ORDER BY id DESC"
        )))
            .bind(target_account_id)
            .fetch_all(pool)
            .await?,
        )
    }

    pub async fn recent(pool: &PgPool, target_account_id: i64) -> AppResult<Vec<AccountWarning>> {
        Ok(sqlx::query_as::<_, AccountWarning>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_warnings \
             WHERE target_account_id = $1 AND created_at >= (now() AT TIME ZONE 'UTC') - interval '3 months' \
             ORDER BY id DESC"
        )))
        .bind(target_account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn status_ids_present(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        let ids: Vec<i64> = self
            .status_ids
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter_map(|s| s.parse::<i64>().ok())
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let present: Vec<i64> = sqlx::query_scalar("SELECT id FROM statuses WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(pool)
            .await?;
        Ok(ids.into_iter().filter(|id| present.contains(id)).collect())
    }

    pub async fn to_log_human_identifier(&self, pool: &PgPool) -> AppResult<String> {
        let Some(target) = self.target_account_id else {
            return Ok(String::new());
        };
        let row: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT username, domain FROM accounts WHERE id = $1")
                .bind(target)
                .fetch_optional(pool)
                .await?;
        Ok(match row {
            Some((username, Some(domain))) => format!("{username}@{domain}"),
            Some((username, None)) => username,
            None => String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_integers_round_trip() {
        for action in [
            Action::None,
            Action::Disable,
            Action::MarkStatusesAsSensitive,
            Action::DeleteStatuses,
            Action::Sensitive,
            Action::Silence,
            Action::Suspend,
        ] {
            assert_eq!(Action::from_i32(action.as_i32()), Some(action));
        }
        assert_eq!(Action::from_i32(999), None);
    }

    #[test]
    fn eligibility_is_inclusive_at_the_window_edge() {
        let now = 1_000_000_000;
        assert!(appeal_eligible(now, now));
        assert!(appeal_eligible(now - APPEAL_WINDOW_SECONDS, now));
        assert!(!appeal_eligible(now - APPEAL_WINDOW_SECONDS - 1, now));
    }

    #[test]
    fn text_normalisation_replaces_nil_with_empty() {
        assert_eq!(normalize_text(None), "");
        assert_eq!(normalize_text(Some("hi")), "hi");
    }
}
