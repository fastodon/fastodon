//! `Admin::ServerCheck`: a server health check, stored in `admin_server_checks`.

#[path = "server_check/database_schema_runner.rs"]
pub mod database_schema_runner;
#[path = "server_check/elastic_search_runner.rs"]
pub mod elastic_search_runner;
#[path = "server_check/media_privacy_runner.rs"]
pub mod media_privacy_runner;
#[path = "server_check/result.rs"]
pub mod result;
#[path = "server_check/rules_runner.rs"]
pub mod rules_runner;
#[path = "server_check/runner.rs"]
pub mod runner;
#[path = "server_check/sidekiq_process_runner.rs"]
pub mod sidekiq_process_runner;
#[path = "server_check/software_version_runner.rs"]
pub mod software_version_runner;

use chrono::{NaiveDateTime, Utc};
use serde_json::{Map, Value};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::policies::Actor;
pub use runner::{Config, Context, Runner, RUNNERS};

/// `enum :status, { unprocessed: 0, running: 1, ok: 2, pending: 3, error: 4 }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unprocessed,
    Running,
    Ok,
    Pending,
    Error,
}

impl Status {
    pub fn value(self) -> i16 {
        match self {
            Status::Unprocessed => 0,
            Status::Running => 1,
            Status::Ok => 2,
            Status::Pending => 3,
            Status::Error => 4,
        }
    }

    pub fn from_value(value: i16) -> Option<Self> {
        Some(match value {
            0 => Status::Unprocessed,
            1 => Status::Running,
            2 => Status::Ok,
            3 => Status::Pending,
            4 => Status::Error,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Status::Unprocessed => "unprocessed",
            Status::Running => "running",
            Status::Ok => "ok",
            Status::Pending => "pending",
            Status::Error => "error",
        }
    }
}

/// `enum :severity, { critical: 0, warning: 1, suggestion: 2 }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Critical,
    Warning,
    Suggestion,
}

impl Severity {
    pub fn value(self) -> i16 {
        match self {
            Severity::Critical => 0,
            Severity::Warning => 1,
            Severity::Suggestion => 2,
        }
    }

    pub fn from_value(value: i16) -> Option<Self> {
        Some(match value {
            0 => Severity::Critical,
            1 => Severity::Warning,
            2 => Severity::Suggestion,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Severity::Critical => "critical",
            Severity::Warning => "warning",
            Severity::Suggestion => "suggestion",
        }
    }
}

pub const COLUMNS: &str = "id, key, status, severity, ignored, data, checked_at, updated_at";

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    key: String,
    status: i16,
    severity: i16,
    ignored: bool,
    data: Option<Value>,
    checked_at: Option<NaiveDateTime>,
    updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServerCheck {
    /// `None` for a record that is not saved yet.
    pub id: Option<i64>,
    pub key: String,
    pub status: Status,
    pub severity: Severity,
    pub ignored: bool,
    pub data: Option<Value>,
    pub checked_at: Option<NaiveDateTime>,
    pub updated_at: Option<NaiveDateTime>,
}

impl From<Row> for ServerCheck {
    fn from(row: Row) -> Self {
        Self {
            id: Some(row.id),
            key: row.key,
            status: Status::from_value(row.status).unwrap_or(Status::Unprocessed),
            severity: Severity::from_value(row.severity).unwrap_or(Severity::Critical),
            ignored: row.ignored,
            data: row.data,
            checked_at: row.checked_at,
            updated_at: Some(row.updated_at),
        }
    }
}

impl ServerCheck {
    /// `new(key:)`, with the column defaults.
    pub fn new(key: &str) -> Self {
        Self {
            id: None,
            key: key.to_owned(),
            status: Status::Unprocessed,
            severity: Severity::Critical,
            ignored: false,
            data: None,
            checked_at: None,
            updated_at: None,
        }
    }

    /// `self.checks`: a check per runner, saved or new, sorted by key.
    pub async fn checks(pool: &PgPool) -> AppResult<Vec<Self>> {
        let keys: Vec<&str> = RUNNERS.iter().map(|runner| runner.key()).collect();
        let mut checks: Vec<Self> = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM admin_server_checks WHERE key = ANY($1)"
        )))
        .bind(&keys)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(Self::from)
        .collect();
        let missing: Vec<&str> = keys
            .iter()
            .copied()
            .filter(|key| !checks.iter().any(|check| check.key == *key))
            .collect();
        checks.extend(missing.into_iter().map(Self::new));
        checks.sort_by(|left, right| left.key.cmp(&right.key));
        Ok(checks)
    }

    /// `self.checks_for(user)`: the checks the user may see, the synchronous ones run.
    pub async fn checks_for(context: &Context<'_>, actor: &Actor<'_>) -> AppResult<Vec<Self>> {
        let mut checks = Vec::new();
        for mut check in Self::checks(context.pool).await? {
            if !check.authorized(actor) {
                continue;
            }
            check.prepare(context).await;
            checks.push(check);
        }
        Ok(checks)
    }

    /// `find_or_initialize_by(key:)`.
    pub async fn find_or_initialize_by_key(pool: &PgPool, key: &str) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM admin_server_checks WHERE key = $1"
        )))
        .bind(key)
        .fetch_optional(pool)
        .await?
        .map_or_else(|| Self::new(key), Self::from))
    }

    pub fn runner(&self) -> Runner {
        Runner::for_key(&self.key)
    }

    pub fn is_async(&self) -> bool {
        self.runner().is_async()
    }

    pub fn is_sync(&self) -> bool {
        self.runner().is_sync()
    }

    pub fn authorized(&self, actor: &Actor<'_>) -> bool {
        self.runner().authorized(actor)
    }

    /// `prepare`: run a synchronous check now.
    pub async fn prepare(&mut self, context: &Context<'_>) {
        if self.is_sync() {
            self.run(context).await;
        }
    }

    /// `run`: record the runner's result, or the exception as an error. Returns the
    /// exception's message, which `run { |e| ... }` receives.
    pub async fn run(&mut self, context: &Context<'_>) -> Option<String> {
        let outcome = self.runner().run(context).await;
        self.checked_at = Some(Utc::now().naive_utc());
        match outcome {
            Ok(result) => {
                self.status = result.status;
                self.data = Some(Value::Object(result.data));
                self.severity = result.severity;
                None
            }
            Err(message) => {
                self.status = Status::Error;
                let mut data = Map::new();
                data.insert("error".to_owned(), Value::String(message.clone()));
                self.data = Some(Value::Object(data));
                Some(message)
            }
        }
    }

    /// `data`: `super || {}`.
    pub fn data(&self) -> Map<String, Value> {
        match &self.data {
            Some(Value::Object(map)) => map.clone(),
            _ => Map::new(),
        }
    }

    /// A string member of `data`.
    pub fn data_str(&self, key: &str) -> Option<String> {
        self.data
            .as_ref()
            .and_then(|data| data.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    pub fn category(&self) -> &'static str {
        if self.ignored {
            return "ignored";
        }
        match self.status {
            Status::Ok => "completed",
            Status::Unprocessed | Status::Running => "unprocessed",
            Status::Error => "error",
            Status::Pending => self.severity.name(),
        }
    }

    /// Not ignored, pending, and critical or a warning.
    pub fn important(&self) -> bool {
        !self.ignored
            && self.status == Status::Pending
            && matches!(self.severity, Severity::Critical | Severity::Warning)
    }

    /// `save`: insert a new record, or write the columns of a saved one.
    pub async fn save(&mut self, pool: &PgPool) -> AppResult<()> {
        let (id, updated_at): (i64, NaiveDateTime) = match self.id {
            None => {
                sqlx::query_as(
                    "INSERT INTO admin_server_checks \
                     (key, status, severity, ignored, data, checked_at, created_at, updated_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, (now() AT TIME ZONE 'UTC'), \
                             (now() AT TIME ZONE 'UTC')) \
                     RETURNING id, updated_at",
                )
                .bind(&self.key)
                .bind(self.status.value())
                .bind(self.severity.value())
                .bind(self.ignored)
                .bind(&self.data)
                .bind(self.checked_at)
                .fetch_one(pool)
                .await?
            }
            Some(id) => {
                sqlx::query_as(
                    "UPDATE admin_server_checks SET key = $2, status = $3, severity = $4, \
                     ignored = $5, data = $6, checked_at = $7, \
                     updated_at = (now() AT TIME ZONE 'UTC') \
                     WHERE id = $1 RETURNING id, updated_at",
                )
                .bind(id)
                .bind(&self.key)
                .bind(self.status.value())
                .bind(self.severity.value())
                .bind(self.ignored)
                .bind(&self.data)
                .bind(self.checked_at)
                .fetch_one(pool)
                .await?
            }
        };
        self.id = Some(id);
        self.updated_at = Some(updated_at);
        Ok(())
    }

    /// `running!`.
    pub async fn running(&mut self, pool: &PgPool) -> AppResult<()> {
        if self.status == Status::Running && self.id.is_some() {
            return Ok(());
        }
        self.status = Status::Running;
        self.save(pool).await
    }

    /// `update_attribute(:ignored, value)`, which saves nothing when the value is unchanged.
    pub async fn update_ignored(&mut self, pool: &PgPool, ignored: bool) -> AppResult<()> {
        if self.ignored == ignored && self.id.is_some() {
            return Ok(());
        }
        self.ignored = ignored;
        self.save(pool).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(key: &str, status: Status, severity: Severity, ignored: bool) -> ServerCheck {
        ServerCheck {
            status,
            severity,
            ignored,
            ..ServerCheck::new(key)
        }
    }

    #[test]
    fn the_category_follows_ignored_then_status_then_severity() {
        use Severity::*;
        use Status::*;
        assert_eq!(check("rules", Pending, Warning, true).category(), "ignored");
        assert_eq!(check("rules", Ok, Warning, false).category(), "completed");
        assert_eq!(
            check("rules", Unprocessed, Warning, false).category(),
            "unprocessed"
        );
        assert_eq!(
            check("rules", Running, Warning, false).category(),
            "unprocessed"
        );
        assert_eq!(check("rules", Error, Warning, false).category(), "error");
        assert_eq!(
            check("rules", Pending, Suggestion, false).category(),
            "suggestion"
        );
        assert_eq!(
            check("rules", Pending, Critical, false).category(),
            "critical"
        );
    }

    #[test]
    fn only_pending_critical_or_warning_checks_that_are_not_ignored_are_important() {
        use Severity::*;
        use Status::*;
        assert!(check("rules", Pending, Critical, false).important());
        assert!(check("rules", Pending, Warning, false).important());
        assert!(!check("rules", Pending, Suggestion, false).important());
        assert!(!check("rules", Pending, Critical, true).important());
        assert!(!check("rules", Error, Critical, false).important());
        assert!(!check("rules", Ok, Critical, false).important());
    }

    #[test]
    fn runners_are_found_by_key_and_unknown_keys_get_the_noop_runner() {
        assert_eq!(Runner::for_key("elastic_search"), Runner::ElasticSearch);
        assert_eq!(Runner::for_key("sidekiq_process"), Runner::SidekiqProcess);
        assert_eq!(Runner::for_key("unknown"), Runner::Noop);
        assert!(Runner::SidekiqProcess.is_sync());
        assert!(Runner::Noop.is_sync());
        assert!(Runner::Rules.is_async());
    }

    #[test]
    fn a_missing_queue_list_is_pending() {
        let result = sidekiq_process_runner::result(&["push", "ingress"]);
        assert!(result.is_pending());
        assert_eq!(
            result.data.get("missing_queues_str"),
            Some(&Value::String("push, ingress".to_owned()))
        );
        assert!(sidekiq_process_runner::result(&[]).is_ok());
    }
}
