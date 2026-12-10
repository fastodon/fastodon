use chrono::{NaiveDate, TimeZone, Utc};
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use super::{
    account_domain_sql, generated_series_days, ParameterMissing, Params, Window, CACHE_TTL_SECONDS,
};
use crate::app::lib::activity_tracker::{ActivityTracker, Kind};
use crate::error::{AppError, AppResult};
use crate::models::trends::history::History;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    ActiveUsers,
    NewUsers,
    Interactions,
    OpenedReports,
    ResolvedReports,
    TagAccounts,
    TagUses,
    TagServers,
    InstanceAccounts,
    InstanceMediaAttachments,
    InstanceReports,
    InstanceStatuses,
    InstanceFollows,
    InstanceFollowers,
}

pub const KEYS: [Key; 14] = [
    Key::ActiveUsers,
    Key::NewUsers,
    Key::Interactions,
    Key::OpenedReports,
    Key::ResolvedReports,
    Key::TagAccounts,
    Key::TagUses,
    Key::TagServers,
    Key::InstanceAccounts,
    Key::InstanceMediaAttachments,
    Key::InstanceReports,
    Key::InstanceStatuses,
    Key::InstanceFollows,
    Key::InstanceFollowers,
];

impl Key {
    pub fn name(self) -> &'static str {
        match self {
            Self::ActiveUsers => "active_users",
            Self::NewUsers => "new_users",
            Self::Interactions => "interactions",
            Self::OpenedReports => "opened_reports",
            Self::ResolvedReports => "resolved_reports",
            Self::TagAccounts => "tag_accounts",
            Self::TagUses => "tag_uses",
            Self::TagServers => "tag_servers",
            Self::InstanceAccounts => "instance_accounts",
            Self::InstanceMediaAttachments => "instance_media_attachments",
            Self::InstanceReports => "instance_reports",
            Self::InstanceStatuses => "instance_statuses",
            Self::InstanceFollows => "instance_follows",
            Self::InstanceFollowers => "instance_followers",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        KEYS.into_iter().find(|key| key.name() == name)
    }

    pub fn with_params(self) -> bool {
        matches!(
            self,
            Self::TagAccounts
                | Self::TagUses
                | Self::TagServers
                | Self::InstanceAccounts
                | Self::InstanceMediaAttachments
                | Self::InstanceReports
                | Self::InstanceStatuses
                | Self::InstanceFollows
                | Self::InstanceFollowers
        )
    }

    pub fn permitted_params(self) -> &'static [&'static str] {
        match self {
            Self::TagAccounts | Self::TagUses | Self::TagServers => &["id"],
            Self::InstanceAccounts
            | Self::InstanceMediaAttachments
            | Self::InstanceReports
            | Self::InstanceStatuses
            | Self::InstanceFollows
            | Self::InstanceFollowers => &["domain", "include_subdomains"],
            _ => &[],
        }
    }

    pub fn unit(self) -> Option<&'static str> {
        match self {
            Self::InstanceMediaAttachments => Some("bytes"),
            _ => None,
        }
    }

    pub fn has_human_value(self) -> bool {
        matches!(self, Self::InstanceMediaAttachments)
    }

    pub fn total_in_time_range(self) -> bool {
        !matches!(
            self,
            Self::InstanceAccounts
                | Self::InstanceMediaAttachments
                | Self::InstanceReports
                | Self::InstanceStatuses
                | Self::InstanceFollows
                | Self::InstanceFollowers
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Measure {
    pub key: Key,
    pub window: Option<Window>,
    pub params: Params,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub total: i64,
    pub previous_total: Option<i64>,
    pub data: Value,
}

pub fn retrieve(
    keys: &[String],
    window: Option<Window>,
    params: &Params,
) -> Result<Vec<Measure>, ParameterMissing> {
    let window = window.map(Window::bounded_to_two_years);
    let mut measures = Vec::new();
    for name in keys {
        let Some(key) = Key::from_name(name) else {
            continue;
        };
        let measure_params = if key.with_params() {
            params.require(name)?.permit(key.permitted_params())
        } else {
            Params::new()
        };
        measures.push(Measure {
            key,
            window,
            params: measure_params,
        });
    }
    Ok(measures)
}

impl Measure {
    pub fn cache_key(&self) -> String {
        format!(
            "metrics/measure/{};{};{}",
            self.key.name(),
            self.window
                .map(|window| window.cache_fragment())
                .unwrap_or_default(),
            self.params.canonicalized()
        )
    }

    fn domain(&self) -> Option<&str> {
        self.params.text("domain")
    }

    fn include_subdomains(&self) -> bool {
        self.params.truthy("include_subdomains")
    }

    fn required_window(&self) -> AppResult<Window> {
        self.window.ok_or_else(|| {
            AppError::InvalidParameter(
                "start_at and end_at are required for this measure".to_owned(),
            )
        })
    }

    fn tag_id(&self) -> AppResult<i64> {
        self.params
            .text("id")
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or(AppError::NotFound)
    }

    pub async fn load(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<Loaded> {
        let cached =
            crate::config::cache::fetch_with_expiry(redis, &self.cache_key(), CACHE_TTL_SECONDS, {
                let pool = pool.clone();
                let mut tracker_redis = redis.clone();
                move || async move { self.perform_queries(&pool, &mut tracker_redis).await }
            })
            .await?;
        Ok(Loaded {
            total: cached["total"].as_i64().unwrap_or_default(),
            previous_total: cached["previous_total"].as_i64(),
            data: cached["data"].clone(),
        })
    }

    async fn perform_queries(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Value> {
        Ok(json!({
            "total": self.perform_total_query(pool, redis).await?,
            "previous_total": self.perform_previous_total_query(pool, redis).await?,
            "data": self.perform_data_query(pool, redis).await?,
        }))
    }

    fn activity_tracker(&self) -> Option<ActivityTracker> {
        match self.key {
            Key::ActiveUsers => Some(ActivityTracker::new("activity:logins", Kind::Unique)),
            Key::Interactions => Some(ActivityTracker::new("activity:interactions", Kind::Basic)),
            _ => None,
        }
    }

    fn history(&self) -> AppResult<History> {
        Ok(History::new("tags", self.tag_id()?))
    }

    pub async fn perform_total_query(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<i64> {
        match self.key {
            Key::ActiveUsers | Key::Interactions => {
                let (first, last) = self.required_window()?.time_period();
                let tracker = self.activity_tracker().expect("a tracker measure");
                Ok(tracker.sum(redis, midnight(first), midnight(last)).await?)
            }
            Key::NewUsers => count_between(
                pool,
                "users",
                "created_at",
                self.required_window()?.time_period(),
            )
            .await
            .map_err(Into::into),
            Key::OpenedReports => count_between(
                pool,
                "reports",
                "created_at",
                self.required_window()?.time_period(),
            )
            .await
            .map_err(Into::into),
            Key::ResolvedReports => {
                count_resolved_between(pool, self.required_window()?.time_period()).await
            }
            Key::TagAccounts => Ok(self
                .history()?
                .aggregate(self.required_window()?.dates())
                .accounts(redis)
                .await?),
            Key::TagUses => Ok(self
                .history()?
                .aggregate(self.required_window()?.dates())
                .uses(redis)
                .await?),
            Key::TagServers => {
                let window = self.required_window()?;
                self.tag_servers_total(pool, window.start_at.timestamp(), window.end_at.timestamp())
                    .await
            }
            Key::InstanceAccounts => self.instance_accounts_total(pool).await,
            Key::InstanceMediaAttachments => self.instance_media_total(pool).await,
            Key::InstanceReports => self.instance_reports_total(pool).await,
            Key::InstanceStatuses => self.instance_statuses_total(pool).await,
            Key::InstanceFollows => self.instance_follows_total(pool, "target_account_id").await,
            Key::InstanceFollowers => self.instance_follows_total(pool, "account_id").await,
        }
    }

    pub async fn perform_previous_total_query(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Option<i64>> {
        if !self.key.total_in_time_range() {
            return Ok(None);
        }
        let window = self.window.ok_or_else(|| {
            AppError::InvalidParameter(
                "start_at and end_at are required for this measure".to_owned(),
            )
        })?;
        let (first, last) = window.previous_time_period();
        let total = match self.key {
            Key::ActiveUsers | Key::Interactions => {
                let tracker = self.activity_tracker().expect("a tracker measure");
                tracker.sum(redis, midnight(first), midnight(last)).await?
            }
            Key::NewUsers => count_between(pool, "users", "created_at", (first, last)).await?,
            Key::OpenedReports => {
                count_between(pool, "reports", "created_at", (first, last)).await?
            }
            Key::ResolvedReports => count_resolved_between(pool, (first, last)).await?,
            Key::TagAccounts => {
                self.history()?
                    .aggregate(window.previous_dates())
                    .accounts(redis)
                    .await?
            }
            Key::TagUses => {
                self.history()?
                    .aggregate(window.previous_dates())
                    .uses(redis)
                    .await?
            }
            Key::TagServers => {
                let previous = window.previous_window();
                self.tag_servers_total(
                    pool,
                    previous.start_at.timestamp(),
                    previous.end_at.timestamp(),
                )
                .await?
            }
            _ => return Ok(None),
        };
        Ok(Some(total))
    }

    pub async fn perform_data_query(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Value> {
        let Some(window) = self.window else {
            return Ok(Value::Array(Vec::new()));
        };
        match self.key {
            Key::ActiveUsers | Key::Interactions => {
                let (first, last) = window.time_period();
                let tracker = self.activity_tracker().expect("a tracker measure");
                let points = tracker.get(redis, midnight(first), midnight(last)).await?;
                Ok(Value::Array(
                    points
                        .into_iter()
                        .map(|(date, value)| {
                            json!({ "date": iso8601_midnight(date), "value": value.to_string() })
                        })
                        .collect(),
                ))
            }
            Key::TagAccounts | Key::TagUses => {
                let history = self.history()?;
                let mut rows = Vec::new();
                for date in window.dates() {
                    let day = history.get(midnight(date));
                    let value = if self.key == Key::TagAccounts {
                        day.accounts(redis).await?
                    } else {
                        day.uses(redis).await?
                    };
                    rows.push(
                        json!({ "date": iso8601_midnight(date), "value": value.to_string() }),
                    );
                }
                Ok(Value::Array(rows))
            }
            _ => self.series_data_query(pool).await,
        }
    }

    fn series_sql(&self) -> String {
        let axis = generated_series_days("$1", "$2");
        match self.key {
            Key::NewUsers => format!(
                "SELECT axis.*, ( \
                   WITH new_users AS ( \
                     SELECT users.id FROM users \
                     WHERE users.account_id >= (date_part('epoch', date_trunc('day', axis.period)::date) * 1000)::bigint << 16 \
                       AND users.account_id < ((date_part('epoch', date_trunc('day', axis.period)::date + ('1 day')::interval)) * 1000)::bigint << 16 \
                   ) SELECT count(*) FROM new_users \
                 ) AS value FROM ( {axis} ) AS axis"
            ),
            Key::OpenedReports => format!(
                "SELECT axis.*, ( \
                   WITH new_reports AS ( \
                     SELECT reports.id FROM reports \
                     WHERE date_trunc('day', reports.created_at)::date = axis.period \
                   ) SELECT count(*) FROM new_reports \
                 ) AS value FROM ( {axis} ) AS axis"
            ),
            Key::ResolvedReports => format!(
                "SELECT axis.*, ( \
                   WITH resolved_reports AS ( \
                     SELECT reports.id FROM reports \
                     WHERE date_trunc('day', reports.action_taken_at)::date = axis.period \
                   ) SELECT count(*) FROM resolved_reports \
                 ) AS value FROM ( {axis} ) AS axis"
            ),
            Key::InstanceAccounts => {
                let predicate = account_domain_sql(self.include_subdomains(), "$3");
                format!(
                    "SELECT axis.*, ( \
                       WITH new_accounts AS ( \
                         SELECT accounts.id FROM accounts \
                         WHERE date_trunc('day', accounts.created_at)::date = axis.period \
                           AND {predicate} \
                       ) SELECT count(*) FROM new_accounts \
                     ) AS value FROM ( {axis} ) AS axis"
                )
            }
            Key::InstanceFollowers => {
                let predicate = account_domain_sql(self.include_subdomains(), "$3");
                format!(
                    "SELECT axis.*, ( \
                       WITH new_followers AS ( \
                         SELECT follows.id FROM follows \
                         INNER JOIN accounts ON follows.account_id = accounts.id \
                         WHERE date_trunc('day', follows.created_at)::date = axis.period \
                           AND {predicate} \
                       ) SELECT count(*) FROM new_followers \
                     ) AS value FROM ( {axis} ) AS axis"
                )
            }
            Key::InstanceFollows => {
                let predicate = account_domain_sql(self.include_subdomains(), "$3");
                format!(
                    "SELECT axis.*, ( \
                       WITH new_follows AS ( \
                         SELECT follows.id FROM follows \
                         INNER JOIN accounts ON follows.target_account_id = accounts.id \
                         WHERE date_trunc('day', follows.created_at)::date = axis.period \
                           AND {predicate} \
                       ) SELECT count(*) FROM new_follows \
                     ) AS value FROM ( {axis} ) AS axis"
                )
            }
            Key::InstanceMediaAttachments => {
                let predicate = account_domain_sql(self.include_subdomains(), "$3");
                format!(
                    "SELECT axis.*, ( \
                       WITH new_media_attachments AS ( \
                         SELECT {MEDIA_SIZE_TOTAL} AS size \
                         FROM media_attachments \
                         INNER JOIN accounts ON accounts.id = media_attachments.account_id \
                         WHERE media_attachments.id >= (date_part('epoch', date_trunc('day', axis.period)::date) * 1000)::bigint << 16 \
                           AND media_attachments.id < ((date_part('epoch', date_trunc('day', axis.period)::date + ('1 day')::interval)) * 1000)::bigint << 16 \
                           AND {predicate} \
                       ) SELECT COALESCE(SUM(size), 0) FROM new_media_attachments \
                     ) AS value FROM ( {axis} ) AS axis"
                )
            }
            Key::InstanceReports => {
                let predicate = account_domain_sql(self.include_subdomains(), "$3");
                format!(
                    "SELECT axis.*, ( \
                       WITH new_reports AS ( \
                         SELECT reports.id FROM reports \
                         INNER JOIN accounts ON accounts.id = reports.target_account_id \
                         WHERE date_trunc('day', reports.created_at)::date = axis.period \
                           AND {predicate} \
                       ) SELECT count(*) FROM new_reports \
                     ) AS value FROM ( {axis} ) AS axis"
                )
            }
            Key::InstanceStatuses => {
                let predicate = account_domain_sql(self.include_subdomains(), "$3");
                format!(
                    "SELECT axis.*, ( \
                       WITH new_statuses AS ( \
                         SELECT statuses.id FROM statuses \
                         INNER JOIN accounts ON accounts.id = statuses.account_id \
                         WHERE statuses.id BETWEEN $4 AND $5 \
                           AND {predicate} \
                           AND date_trunc('day', statuses.created_at)::date = axis.period \
                       ) SELECT count(*) FROM new_statuses \
                     ) AS value FROM ( {axis} ) AS axis"
                )
            }
            Key::TagServers => format!(
                "SELECT axis.*, ( \
                   WITH tag_servers AS ( \
                     SELECT DISTINCT accounts.domain FROM statuses \
                     INNER JOIN statuses_tags ON statuses.id = statuses_tags.status_id \
                     INNER JOIN accounts ON statuses.account_id = accounts.id \
                     WHERE statuses_tags.tag_id = $3 \
                       AND statuses.id BETWEEN $4 AND $5 \
                       AND date_trunc('day', statuses.created_at)::date = axis.period \
                   ) SELECT COUNT(*) FROM tag_servers \
                 ) AS value FROM ( {axis} ) as axis"
            ),
            Key::ActiveUsers | Key::Interactions | Key::TagAccounts | Key::TagUses => String::new(),
        }
    }

    async fn series_data_query(&self, pool: &PgPool) -> AppResult<Value> {
        let sql = self.series_sql();
        let mut query = sqlx::query_as::<_, (NaiveDate, i64)>(sqlx::AssertSqlSafe(&*sql))
            .bind(self.window.map(|window| window.start_at.naive_utc()))
            .bind(self.window.map(|window| window.end_at.naive_utc()));
        match self.key {
            Key::InstanceAccounts
            | Key::InstanceFollowers
            | Key::InstanceFollows
            | Key::InstanceMediaAttachments
            | Key::InstanceReports => {
                query = query.bind(self.domain().map(str::to_owned));
            }
            Key::InstanceStatuses => {
                query = query
                    .bind(self.domain().map(str::to_owned))
                    .bind(self.window.map(|window| window.earliest_status_id()))
                    .bind(self.window.map(|window| window.latest_status_id()));
            }
            Key::TagServers => {
                query = query
                    .bind(self.tag_id()?)
                    .bind(self.window.map(|window| window.earliest_status_id()))
                    .bind(self.window.map(|window| window.latest_status_id()));
            }
            _ => {}
        }
        let rows = query.fetch_all(pool).await?;
        Ok(Value::Array(
            rows.into_iter()
                .map(|(period, value)| {
                    json!({ "date": period.to_string(), "value": value.to_string() })
                })
                .collect(),
        ))
    }

    async fn tag_servers_total(&self, pool: &PgPool, start: i64, end: i64) -> AppResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COUNT(DISTINCT accounts.domain) FROM statuses \
             INNER JOIN statuses_tags ON statuses_tags.status_id = statuses.id \
             INNER JOIN accounts ON accounts.id = statuses.account_id \
             WHERE statuses_tags.tag_id = $1 AND statuses.id BETWEEN $2 AND $3",
        )
        .bind(self.tag_id()?)
        .bind(crate::support::snowflake::id_at_seconds(start))
        .bind(crate::support::snowflake::id_at_seconds(end))
        .fetch_one(pool)
        .await?)
    }

    fn domain_scope(&self, column: &str) -> String {
        match (self.domain(), self.include_subdomains()) {
            (None, _) => format!("{column} IS NULL"),
            (Some(_), false) => format!("{column} = $1"),
            (Some(_), true) => format!(
                "{column} IN (SELECT domain FROM instances WHERE reverse('.' || domain) LIKE reverse($1))"
            ),
        }
    }

    fn domain_bind(&self) -> Option<String> {
        let domain = self.domain()?;
        Some(if self.include_subdomains() {
            format!("%.{domain}")
        } else {
            domain.to_owned()
        })
    }

    async fn scalar_with_domain(&self, pool: &PgPool, sql: &str) -> AppResult<i64> {
        let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql));
        if let Some(bind) = self.domain_bind() {
            query = query.bind(bind);
        }
        Ok(query.fetch_one(pool).await?)
    }

    async fn instance_accounts_total(&self, pool: &PgPool) -> AppResult<i64> {
        let scope = self.domain_scope("accounts.domain");
        self.scalar_with_domain(
            pool,
            &format!("SELECT COUNT(*) FROM accounts WHERE {scope}"),
        )
        .await
    }

    async fn instance_media_total(&self, pool: &PgPool) -> AppResult<i64> {
        let scope = self.domain_scope("accounts.domain");
        self.scalar_with_domain(
            pool,
            &format!(
                "SELECT COALESCE(SUM({MEDIA_SIZE_TOTAL}), 0) FROM media_attachments \
                 INNER JOIN accounts ON accounts.id = media_attachments.account_id WHERE {scope}"
            ),
        )
        .await
    }

    async fn instance_reports_total(&self, pool: &PgPool) -> AppResult<i64> {
        let scope = self.domain_scope("accounts.domain");
        self.scalar_with_domain(
            pool,
            &format!(
                "SELECT COUNT(*) FROM reports WHERE reports.target_account_id IN \
                 (SELECT accounts.id FROM accounts WHERE {scope})"
            ),
        )
        .await
    }

    async fn instance_statuses_total(&self, pool: &PgPool) -> AppResult<i64> {
        let scope = self.domain_scope("accounts.domain");
        self.scalar_with_domain(
            pool,
            &format!(
                "SELECT COUNT(*) FROM statuses \
                 INNER JOIN accounts ON accounts.id = statuses.account_id WHERE {scope}"
            ),
        )
        .await
    }

    async fn instance_follows_total(&self, pool: &PgPool, column: &str) -> AppResult<i64> {
        let scope = self.domain_scope("accounts.domain");
        self.scalar_with_domain(
            pool,
            &format!(
                "SELECT COUNT(*) FROM follows \
                 INNER JOIN accounts ON accounts.id = follows.{column} WHERE {scope}"
            ),
        )
        .await
    }
}

pub const MEDIA_SIZE_TOTAL: &str = "COALESCE(media_attachments.file_file_size, 0) + COALESCE(media_attachments.thumbnail_file_size, 0)";

fn midnight(date: NaiveDate) -> chrono::DateTime<Utc> {
    Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("midnight is valid"))
}

fn iso8601_midnight(date: NaiveDate) -> String {
    format!("{date}T00:00:00Z")
}

async fn count_between(
    pool: &PgPool,
    table: &str,
    column: &str,
    period: (NaiveDate, NaiveDate),
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM {table} WHERE {column} BETWEEN $1 AND $2"
    )))
    .bind(period.0)
    .bind(period.1)
    .fetch_one(pool)
    .await
}

async fn count_resolved_between(pool: &PgPool, period: (NaiveDate, NaiveDate)) -> AppResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM reports \
         WHERE reports.action_taken_at IS NOT NULL AND reports.action_taken_at BETWEEN $1 AND $2",
    )
    .bind(period.0)
    .bind(period.1)
    .fetch_one(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::admin::metrics::ParamValue;
    use chrono::DateTime;

    fn window() -> Window {
        Window::new(
            DateTime::parse_from_rfc3339("2026-07-27T07:45:26.636076Z").unwrap(),
            DateTime::parse_from_rfc3339("2026-07-30T07:45:26.637025Z").unwrap(),
        )
    }

    #[test]
    fn the_registry_names_every_upstream_measure() {
        let names: Vec<&str> = KEYS.iter().map(|key| key.name()).collect();
        assert_eq!(
            names,
            vec![
                "active_users",
                "new_users",
                "interactions",
                "opened_reports",
                "resolved_reports",
                "tag_accounts",
                "tag_uses",
                "tag_servers",
                "instance_accounts",
                "instance_media_attachments",
                "instance_reports",
                "instance_statuses",
                "instance_follows",
                "instance_followers",
            ]
        );
        assert!(Key::from_name("nonexistent").is_none());
    }

    #[test]
    fn retrieve_skips_unknown_keys_and_requires_nested_params() {
        let params = Params::new().with(
            "instance_accounts",
            ParamValue::Nested(
                Params::new()
                    .with_text("domain", "example.com")
                    .with("include_subdomains", ParamValue::Bool(true))
                    .with_text("unrelated", "x"),
            ),
        );
        let measures = retrieve(
            &[
                "new_users".to_owned(),
                "nonexistent".to_owned(),
                "instance_accounts".to_owned(),
            ],
            Some(window()),
            &params,
        )
        .unwrap();
        assert_eq!(measures.len(), 2);
        assert_eq!(measures[0].key, Key::NewUsers);
        assert_eq!(measures[0].params, Params::new());
        assert_eq!(measures[1].params.text("domain"), Some("example.com"));
        assert!(measures[1].params.text("unrelated").is_none());

        assert!(retrieve(&["tag_uses".to_owned()], Some(window()), &params).is_err());
    }

    #[test]
    fn cache_keys_match_the_ruby_join() {
        let measure = Measure {
            key: Key::NewUsers,
            window: Some(window()),
            params: Params::new(),
        };
        assert_eq!(
            measure.cache_key(),
            "metrics/measure/new_users;2026-07-27T07:45:26+00:00;2026-07-30T07:45:26+00:00;"
        );

        let measure = Measure {
            key: Key::InstanceMediaAttachments,
            window: Some(window()),
            params: Params::new().with_text("domain", "example.com"),
        };
        assert_eq!(
            measure.cache_key(),
            "metrics/measure/instance_media_attachments;2026-07-27T07:45:26+00:00;2026-07-30T07:45:26+00:00;domain=example.com"
        );
    }

    #[test]
    fn the_serializer_facts_match_upstream() {
        assert_eq!(Key::InstanceMediaAttachments.unit(), Some("bytes"));
        assert!(Key::InstanceMediaAttachments.has_human_value());
        assert!(!Key::InstanceMediaAttachments.total_in_time_range());
        assert!(Key::NewUsers.unit().is_none());
        assert!(!Key::NewUsers.has_human_value());
        assert!(Key::NewUsers.total_in_time_range());
        assert!(Key::TagServers.total_in_time_range());
        assert!(Key::TagServers.with_params());
        assert!(!Key::ActiveUsers.with_params());
    }

    #[test]
    fn the_subdomain_series_predicate_carries_the_wildcard() {
        let measure = Measure {
            key: Key::InstanceAccounts,
            window: Some(window()),
            params: Params::new()
                .with_text("domain", "example.com")
                .with("include_subdomains", ParamValue::Bool(true)),
        };
        assert!(measure.series_sql().contains("reverse('%.' || $3::text)"));
        assert_eq!(measure.domain_bind(), Some("%.example.com".to_owned()));

        let measure = Measure {
            key: Key::InstanceAccounts,
            window: Some(window()),
            params: Params::new().with_text("domain", "example.com"),
        };
        assert!(measure.series_sql().contains("accounts.domain = $3::text"));
        assert_eq!(measure.domain_bind(), Some("example.com".to_owned()));
    }

    #[test]
    fn a_missing_domain_scopes_to_local_accounts() {
        let measure = Measure {
            key: Key::InstanceAccounts,
            window: Some(window()),
            params: Params::new(),
        };
        assert_eq!(
            measure.domain_scope("accounts.domain"),
            "accounts.domain IS NULL"
        );
        assert!(measure.domain_bind().is_none());
    }
}
