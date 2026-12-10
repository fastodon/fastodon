use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, QueryBuilder};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidParameter(pub String);

impl InvalidParameter {
    fn unknown(kind: &str, value: &str) -> Self {
        Self(format!("Unknown {kind}: {value}"))
    }
}

#[derive(Debug, Error)]
pub enum FilterExecutionError {
    #[error("{0}")]
    InvalidParameter(String),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

impl From<InvalidParameter> for FilterExecutionError {
    fn from(value: InvalidParameter) -> Self {
        Self::InvalidParameter(value.0)
    }
}

fn strip(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
}

pub mod account {
    use super::*;

    pub const KEYS: [&str; 10] = [
        "origin",
        "status",
        "role_ids",
        "username",
        "by_domain",
        "display_name",
        "email",
        "ip",
        "invited_by",
        "order",
    ];

    pub const IGNORED_PARAMS: [&str; 1] = ["page"];

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Scope {
        Local,
        Remote,
        StatusActive,
        StatusPending,
        StatusSuspended,
        StatusDisabled,
        StatusSilenced,
        StatusSensitized,
        ByDomain(String),
        Username(String),
        DisplayName(String),
        Email(String),
        Ip(String),
        NoneForInvalidIp,
        InvitedBy(String),
        RoleIds(Vec<String>),
        OrderActive,
        OrderRecent,
    }

    pub fn scope_for(key: &str, value: &str) -> Result<Scope, InvalidParameter> {
        Ok(match key {
            "origin" => match value {
                "local" => Scope::Local,
                "remote" => Scope::Remote,
                other => return Err(InvalidParameter::unknown("origin", other)),
            },
            "status" => match value {
                "active" => Scope::StatusActive,
                "pending" => Scope::StatusPending,
                "suspended" => Scope::StatusSuspended,
                "disabled" => Scope::StatusDisabled,
                "silenced" => Scope::StatusSilenced,
                "sensitized" => Scope::StatusSensitized,
                other => return Err(InvalidParameter::unknown("status", other)),
            },
            "order" => match value {
                "active" => Scope::OrderActive,
                "recent" => Scope::OrderRecent,
                other => return Err(InvalidParameter::unknown("order", other)),
            },
            "by_domain" => Scope::ByDomain(strip(value).to_owned()),
            "username" => Scope::Username(
                strip(value)
                    .strip_prefix('@')
                    .unwrap_or(strip(value))
                    .to_owned(),
            ),
            "display_name" => Scope::DisplayName(strip(value).to_owned()),
            "email" => Scope::Email(strip(value).to_owned()),
            "ip" => {
                if is_valid_ip(value) {
                    Scope::Ip(value.to_owned())
                } else {
                    Scope::NoneForInvalidIp
                }
            }
            "invited_by" => Scope::InvitedBy(value.to_owned()),
            "role_ids" => Scope::RoleIds(vec![value.to_owned()]),
            other => return Err(InvalidParameter::unknown("filter", other)),
        })
    }

    fn is_valid_ip(value: &str) -> bool {
        let (address, prefix) = match value.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (value, None),
        };

        let parsed = address.parse::<std::net::IpAddr>();

        let Ok(parsed) = parsed else { return false };

        match prefix {
            None => true,
            Some(prefix) => {
                let max = if parsed.is_ipv4() { 32 } else { 128 };
                prefix.parse::<u32>().is_ok_and(|bits| bits <= max)
            }
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let drop_origin = params
            .iter()
            .any(|(key, value)| key == "origin" && value == "remote")
            && params
                .iter()
                .any(|(key, value)| key == "by_domain" && !is_blank(value));

        let mut scopes = Vec::new();

        for (key, value) in params {
            if drop_origin && key == "origin" {
                continue;
            }

            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }

            if is_blank(value) {
                continue;
            }

            scopes.push(scope_for(key, value)?);
        }

        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let needs_ips = scopes.iter().any(|scope| matches!(scope, Scope::Ip(_)));
        let mut query = scoped_query(&scopes);
        let order = order_for(&scopes);

        if needs_ips {
            query.push(" GROUP BY accounts.id, users.id, account_stats.id");
        }
        if let Some(order) = order {
            query.push(order);
        }

        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }

    fn order_for(scopes: &[Scope]) -> Option<&'static str> {
        let mut order = None;
        for scope in scopes {
            match scope {
                Scope::OrderActive => {
                    order = Some(
                        " ORDER BY COALESCE(users.current_sign_in_at, \
                     account_stats.last_status_at, to_timestamp(0)) DESC, accounts.id DESC",
                    )
                }
                Scope::OrderRecent => order = Some(" ORDER BY accounts.id DESC"),
                _ => {}
            }
        }
        order
    }

    fn scoped_query(scopes: &[Scope]) -> QueryBuilder<Postgres> {
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT accounts.id FROM accounts \
             LEFT JOIN users ON users.account_id = accounts.id \
             LEFT JOIN account_stats ON account_stats.account_id = accounts.id",
        );
        let needs_ips = scopes.iter().any(|scope| matches!(scope, Scope::Ip(_)));
        let needs_invite = scopes
            .iter()
            .any(|scope| matches!(scope, Scope::InvitedBy(_)));
        if needs_ips {
            query.push(" LEFT JOIN user_ips ON user_ips.user_id = users.id");
        }
        if needs_invite {
            query.push(" LEFT JOIN invites ON invites.id = users.invite_id");
        }
        query.push(" WHERE accounts.id <> -99");

        for scope in scopes {
            match scope {
                Scope::Local => {
                    query.push(" AND accounts.domain IS NULL");
                }
                Scope::Remote => {
                    query.push(" AND accounts.domain IS NOT NULL");
                }
                Scope::StatusActive => {
                    query.push(" AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL");
                }
                Scope::StatusPending => {
                    query.push(" AND users.approved = FALSE");
                }
                Scope::StatusSuspended => {
                    query.push(" AND accounts.suspended_at IS NOT NULL");
                }
                Scope::StatusDisabled => {
                    query.push(" AND users.disabled = TRUE AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL");
                }
                Scope::StatusSilenced => {
                    query.push(" AND accounts.silenced_at IS NOT NULL");
                }
                Scope::StatusSensitized => {
                    query.push(" AND accounts.sensitized_at IS NOT NULL");
                }
                Scope::ByDomain(value) => {
                    query.push(" AND accounts.domain = ").push_bind(value);
                }
                Scope::Username(value) => {
                    query
                        .push(" AND lower(accounts.username::text) LIKE lower(")
                        .push_bind(format!("{value}%"))
                        .push(")");
                }
                Scope::DisplayName(value) => {
                    query
                        .push(" AND accounts.display_name LIKE ")
                        .push_bind(format!("{value}%"));
                }
                Scope::Email(value) => {
                    query
                        .push(" AND users.email LIKE ")
                        .push_bind(format!("{value}%"));
                }
                Scope::Ip(value) => {
                    query
                        .push(" AND user_ips.ip <<= ")
                        .push_bind(value)
                        .push("::inet");
                }
                Scope::NoneForInvalidIp => {
                    query.push(" AND FALSE");
                }
                Scope::InvitedBy(value) => {
                    query.push(" AND invites.user_id::text = ").push_bind(value);
                }
                Scope::RoleIds(values) => {
                    query
                        .push(" AND users.role_id::text = ANY(")
                        .push_bind(values)
                        .push(")");
                }
                Scope::OrderActive | Scope::OrderRecent => {}
            };
        }

        query
    }

    pub async fn execute_paginated(
        pool: &PgPool,
        params: &[(String, String)],
        limit: i64,
        cursor: crate::models::paginable::Cursor,
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query = scoped_query(&scopes);
        let reverse_after_fetch = cursor.is_min_id_paged();

        if reverse_after_fetch {
            if let Some(min_id) = cursor.min_id {
                query.push(" AND accounts.id > ").push_bind(min_id);
            }
            if let Some(max_id) = cursor.max_id {
                query.push(" AND accounts.id < ").push_bind(max_id);
            }
        } else {
            if let Some(max_id) = cursor.max_id {
                query.push(" AND accounts.id < ").push_bind(max_id);
            }
            if let Some(since_id) = cursor.since_id {
                query.push(" AND accounts.id > ").push_bind(since_id);
            }
        }

        if scopes.iter().any(|scope| matches!(scope, Scope::Ip(_))) {
            query.push(" GROUP BY accounts.id, users.id, account_stats.id");
        }
        if reverse_after_fetch {
            query
                .push(" ORDER BY accounts.id ASC LIMIT ")
                .push_bind(limit);
        } else {
            query
                .push(" ORDER BY accounts.id DESC LIMIT ")
                .push_bind(limit);
        }

        let mut ids = query.build_query_scalar::<i64>().fetch_all(pool).await?;
        if reverse_after_fetch {
            ids.reverse();
        }
        Ok(ids)
    }
}

pub mod relationship {
    use super::*;

    pub const KEYS: [&str; 6] = [
        "relationship",
        "status",
        "by_domain",
        "activity",
        "order",
        "location",
    ];

    pub const IGNORED_PARAMS: [&str; 2] = ["relationship", "page"];

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Scope {
        Following,
        FollowedBy,
        Mutual,
        Invited,
        ByDomain(String),
        Local,
        Remote,
        StatusMoved,
        StatusPrimary,
        OrderActive,
        OrderRecentFollow,
        ActivityDormant,
    }

    pub fn scope_for(key: &str, value: &str) -> Result<Scope, InvalidParameter> {
        Ok(match key {
            "relationship" => match value {
                "following" => Scope::Following,
                "followed_by" => Scope::FollowedBy,
                "mutual" => Scope::Mutual,
                "invited" => Scope::Invited,
                other => return Err(InvalidParameter::unknown("relationship", other)),
            },
            "by_domain" => Scope::ByDomain(value.to_owned()),
            "location" => match value {
                "local" => Scope::Local,
                "remote" => Scope::Remote,
                other => return Err(InvalidParameter::unknown("location", other)),
            },
            "status" => match value {
                "moved" => Scope::StatusMoved,
                "primary" => Scope::StatusPrimary,
                other => return Err(InvalidParameter::unknown("status", other)),
            },
            "order" => match value {
                "active" => Scope::OrderActive,
                "recent" => Scope::OrderRecentFollow,
                other => return Err(InvalidParameter::unknown("order", other)),
            },
            "activity" => match value {
                "dormant" => Scope::ActivityDormant,
                other => return Err(InvalidParameter::unknown("activity", other)),
            },
            other => return Err(InvalidParameter::unknown("filter", other)),
        })
    }

    pub fn with_defaults(params: &[(String, String)]) -> Vec<(String, String)> {
        let mut params = params.to_vec();

        let mut set_default =
            |key: &str, default: &str| match params.iter_mut().find(|(name, _)| name == key) {
                Some(entry) if is_blank(&entry.1) => entry.1 = default.to_owned(),
                None => params.push((key.to_owned(), default.to_owned())),
                _ => {}
            };

        set_default("relationship", "following");
        set_default("order", "recent");

        params
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let params = with_defaults(params);

        let relationship = params
            .iter()
            .find(|(key, _)| key == "relationship")
            .map(|(_, value)| strip(value))
            .unwrap_or("");

        let mut scopes = vec![scope_for("relationship", relationship)?];

        for (key, value) in &params {
            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }

            if is_blank(value) {
                continue;
            }

            scopes.push(scope_for(key, strip(value))?);
        }

        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        account_id: i64,
        params: &[(String, String)],
        now: DateTime<Utc>,
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let params_with_defaults = with_defaults(params);
        let relationship = params_with_defaults
            .iter()
            .find(|(key, _)| key == "relationship")
            .map(|(_, value)| strip(value))
            .unwrap_or("following");
        let scopes = results(params)?;

        let mut query = QueryBuilder::<Postgres>::new("SELECT accounts.id FROM accounts");
        match relationship {
            "following" => {
                query.push(
                    " JOIN follows relationship_follows \
                     ON relationship_follows.target_account_id = accounts.id",
                );
            }
            "followed_by" | "mutual" => {
                query.push(
                    " JOIN follows relationship_follows \
                     ON relationship_follows.account_id = accounts.id",
                );
            }
            "invited" => {
                query.push(
                    " JOIN users invited_users ON invited_users.account_id = accounts.id \
                     JOIN invites relationship_invites ON relationship_invites.id = invited_users.invite_id",
                );
            }
            _ => unreachable!("validated by results"),
        }
        query.push(" LEFT JOIN account_stats ON account_stats.account_id = accounts.id WHERE TRUE");
        match relationship {
            "following" => {
                query
                    .push(" AND relationship_follows.account_id = ")
                    .push_bind(account_id);
            }
            "followed_by" | "mutual" => {
                query
                    .push(" AND relationship_follows.target_account_id = ")
                    .push_bind(account_id);
                if relationship == "mutual" {
                    query
                        .push(
                            " AND EXISTS (SELECT 1 FROM follows reciprocal \
                             WHERE reciprocal.account_id = ",
                        )
                        .push_bind(account_id)
                        .push(" AND reciprocal.target_account_id = accounts.id)");
                }
            }
            "invited" => {
                query
                    .push(
                        " AND relationship_invites.user_id = \
                         (SELECT id FROM users WHERE account_id = ",
                    )
                    .push_bind(account_id)
                    .push(" LIMIT 1)");
            }
            _ => unreachable!(),
        }

        let mut order = None;
        for scope in scopes.into_iter().skip(1) {
            match scope {
                Scope::ByDomain(value) => {
                    query.push(" AND accounts.domain = ").push_bind(value);
                }
                Scope::Local => {
                    query.push(" AND accounts.domain IS NULL");
                }
                Scope::Remote => {
                    query.push(" AND accounts.domain IS NOT NULL");
                }
                Scope::StatusMoved => {
                    query.push(" AND accounts.moved_to_account_id IS NOT NULL");
                }
                Scope::StatusPrimary => {
                    query.push(" AND accounts.moved_to_account_id IS NULL");
                }
                Scope::OrderActive => {
                    order = Some(" ORDER BY account_stats.last_status_at DESC NULLS LAST")
                }
                Scope::OrderRecentFollow if relationship == "invited" => {
                    order = Some(" ORDER BY accounts.id DESC")
                }
                Scope::OrderRecentFollow => order = Some(" ORDER BY relationship_follows.id DESC"),
                Scope::ActivityDormant => {
                    query
                        .push(
                            " AND account_stats.account_id IS NOT NULL \
                             AND (account_stats.last_status_at IS NULL OR \
                             account_stats.last_status_at < ",
                        )
                        .push_bind(now - chrono::Months::new(1))
                        .push(")");
                }
                Scope::Following | Scope::FollowedBy | Scope::Mutual | Scope::Invited => {}
            };
        }
        if let Some(order) = order {
            query.push(order);
        }

        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

pub mod announcement {
    use super::*;

    pub const KEYS: [&str; 2] = ["published", "unpublished"];
    pub const IGNORED_PARAMS: [&str; 1] = ["page"];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Scope {
        Published,
        Unpublished,
    }

    pub fn scope_for(key: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "published" => Ok(Scope::Published),
            "unpublished" => Ok(Scope::Unpublished),
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();

        for (key, value) in params {
            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }

            if is_blank(value) {
                continue;
            }

            scopes.push(scope_for(key)?);
        }

        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query =
            QueryBuilder::<Postgres>::new("SELECT announcements.id FROM announcements WHERE TRUE");
        for scope in scopes {
            match scope {
                Scope::Published => query.push(" AND announcements.published = TRUE"),
                Scope::Unpublished => query.push(" AND announcements.published = FALSE"),
            };
        }
        query.push(format!(
            " ORDER BY {} ASC",
            crate::models::announcement::COALESCED_CHRONOLOGY_TIMESTAMPS
        ));
        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

pub mod invite {
    use super::*;

    pub const KEYS: [&str; 2] = ["available", "expired"];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Scope {
        Available,
        Expired,
    }

    pub fn scope_for(key: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "available" => Ok(Scope::Available),
            "expired" => Ok(Scope::Expired),
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();

        for (key, value) in params {
            if is_blank(value) {
                continue;
            }

            scopes.push(scope_for(key)?);
        }

        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
        now: DateTime<Utc>,
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query = QueryBuilder::<Postgres>::new("SELECT invites.id FROM invites WHERE TRUE");
        for scope in scopes {
            match scope {
                Scope::Available => {
                    query
                        .push(" AND (invites.expires_at IS NULL OR invites.expires_at >= ")
                        .push_bind(now)
                        .push(")");
                }
                Scope::Expired => {
                    query
                        .push(" AND invites.expires_at IS NOT NULL AND invites.expires_at < ")
                        .push_bind(now);
                }
            };
        }
        query.push(" ORDER BY invites.created_at DESC");
        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

pub mod follow_recommendation {
    use super::*;

    pub const KEYS: [&str; 2] = ["language", "status"];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Branch {
        Suppressed,
        Recommended,
    }

    pub fn branch(status: Option<&str>) -> Branch {
        match status {
            Some("suppressed") => Branch::Suppressed,
            _ => Branch::Recommended,
        }
    }

    pub fn usable_language(locale: &str, available: &[&str]) -> Option<String> {
        if available.contains(&locale) {
            return Some(locale.to_owned());
        }

        let prefix = locale.split(['_', '-']).next().unwrap_or("");

        if available.contains(&prefix) {
            return Some(prefix.to_owned());
        }

        None
    }

    pub async fn execute(
        pool: &PgPool,
        status: Option<&str>,
        language: Option<&str>,
    ) -> Result<Vec<i64>, sqlx::Error> {
        match branch(status) {
            Branch::Suppressed => {
                sqlx::query_scalar(
                    "SELECT accounts.id FROM accounts \
                     JOIN follow_recommendation_suppressions suppressions \
                       ON suppressions.account_id = accounts.id \
                     ORDER BY suppressions.id DESC",
                )
                .fetch_all(pool)
                .await
            }
            Branch::Recommended => {
                let mut query = QueryBuilder::<Postgres>::new(
                    "SELECT accounts.id FROM accounts \
                     JOIN global_follow_recommendations recommendations \
                       ON recommendations.account_id = accounts.id \
                     JOIN account_summaries \
                       ON account_summaries.account_id = recommendations.account_id \
                     WHERE NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions suppressions \
                       WHERE suppressions.account_id = recommendations.account_id) ORDER BY CASE",
                );
                match language {
                    Some(language) => {
                        query
                            .push(" WHEN account_summaries.language = ")
                            .push_bind(language)
                            .push(" THEN 1");
                    }
                    None => {
                        query.push(" WHEN account_summaries.language IS NULL THEN 1");
                    }
                }
                query.push(" ELSE 2 END ASC, recommendations.rank DESC");
                query.build_query_scalar::<i64>().fetch_all(pool).await
            }
        }
    }
}

pub mod custom_emoji {
    use super::*;

    pub const KEYS: [&str; 4] = ["local", "remote", "by_domain", "shortcode"];
    pub const IGNORED_PARAMS: [&str; 1] = ["page"];

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Scope {
        Local,
        Remote,
        ByDomain(String),
        Shortcode(String),
    }

    pub fn scope_for(key: &str, value: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "local" => Ok(Scope::Local),
            "remote" => Ok(Scope::Remote),
            "by_domain" => Ok(Scope::ByDomain(value.to_owned())),
            "shortcode" => Ok(Scope::Shortcode(strip(value).to_owned())),
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn relevant_params(params: &[(String, String)]) -> Vec<(String, String)> {
        let local_present = params
            .iter()
            .any(|(key, value)| key == "local" && !is_blank(value));
        params
            .iter()
            .filter(|(key, _)| !(local_present && key == "by_domain"))
            .cloned()
            .collect()
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();
        for (key, value) in relevant_params(params) {
            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }
            if is_blank(&value) {
                continue;
            }
            scopes.push(scope_for(&key, &value)?);
        }
        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT custom_emojis.id FROM custom_emojis \
             LEFT JOIN custom_emoji_categories \
               ON custom_emoji_categories.id = custom_emojis.category_id WHERE TRUE",
        );
        let mut order = "ORDER BY custom_emojis.domain ASC, custom_emojis.shortcode ASC".to_owned();

        for scope in scopes {
            match scope {
                Scope::Local => {
                    query.push(" AND custom_emojis.domain IS NULL");
                    order = "ORDER BY custom_emoji_categories.name ASC NULLS FIRST, \
                             custom_emojis.shortcode ASC"
                        .to_owned();
                }
                Scope::Remote => {
                    query.push(" AND custom_emojis.domain IS NOT NULL");
                }
                Scope::ByDomain(domain) => {
                    query.push(" AND custom_emojis.domain = ").push_bind(domain);
                }
                Scope::Shortcode(shortcode) => {
                    let escaped = crate::models::application_record::sanitize_sql_like(&shortcode);
                    query
                        .push(" AND custom_emojis.shortcode ILIKE ")
                        .push_bind(format!("%{escaped}%"));
                }
            }
        }

        query.push(format!(" {order}"));
        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

pub mod instance {
    use super::*;

    pub const KEYS: [&str; 3] = ["limited", "by_domain", "availability"];

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Scope {
        Limited,
        Allowed,
        ByDomain(String),
        Failing,
        Unavailable,
    }

    pub fn scope_for(key: &str, value: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "limited" => Ok(Scope::Limited),
            "allowed" => Ok(Scope::Allowed),
            "by_domain" => Ok(Scope::ByDomain(value.to_owned())),
            "availability" => match value {
                "failing" => Ok(Scope::Failing),
                "unavailable" => Ok(Scope::Unavailable),
                other => Err(InvalidParameter::unknown("availability", other)),
            },
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();
        for (key, value) in params {
            if is_blank(value) {
                continue;
            }
            scopes.push(scope_for(key, strip(value))?);
        }
        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
        warning_domains: &[String],
    ) -> Result<Vec<String>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query =
            QueryBuilder::<Postgres>::new("SELECT instances.domain FROM instances WHERE TRUE");
        let mut order = "ORDER BY instances.accounts_count DESC".to_owned();

        for scope in scopes {
            match scope {
                Scope::Limited => {
                    query.push(
                        " AND EXISTS (SELECT 1 FROM domain_blocks \
                         WHERE domain_blocks.domain = instances.domain)",
                    );
                    order = "ORDER BY (SELECT MAX(id) FROM domain_blocks \
                             WHERE domain_blocks.domain = instances.domain) DESC"
                        .to_owned();
                }
                Scope::Allowed => {
                    query.push(
                        " AND EXISTS (SELECT 1 FROM domain_allows \
                         WHERE domain_allows.domain = instances.domain)",
                    );
                    order = "ORDER BY (SELECT MAX(id) FROM domain_allows \
                             WHERE domain_allows.domain = instances.domain) DESC"
                        .to_owned();
                }
                Scope::ByDomain(domain) => {
                    query
                        .push(" AND instances.domain ILIKE ")
                        .push_bind(format!(
                            "%{}%",
                            crate::models::application_record::sanitize_sql_like(&domain)
                        ));
                }
                Scope::Failing => {
                    query
                        .push(" AND instances.domain = ANY(")
                        .push_bind(warning_domains.to_vec())
                        .push(")");
                }
                Scope::Unavailable => {
                    query.push(
                        " AND EXISTS (SELECT 1 FROM unavailable_domains \
                         WHERE unavailable_domains.domain = instances.domain)",
                    );
                }
            }
        }

        query.push(format!(" {order}"));
        Ok(query.build_query_scalar::<String>().fetch_all(pool).await?)
    }
}

pub mod admin_appeal {
    use super::*;

    pub const KEYS: [&str; 1] = ["status"];
    pub const IGNORED_PARAMS: [&str; 1] = ["page"];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Scope {
        Approved,
        Rejected,
        Pending,
    }

    pub fn scope_for(key: &str, value: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "status" => match value {
                "approved" => Ok(Scope::Approved),
                "rejected" => Ok(Scope::Rejected),
                "pending" => Ok(Scope::Pending),
                other => Err(InvalidParameter::unknown("status", other)),
            },
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();
        for (key, value) in params {
            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }
            if is_blank(value) {
                continue;
            }
            scopes.push(scope_for(key, strip(value))?);
        }
        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query = QueryBuilder::<Postgres>::new("SELECT appeals.id FROM appeals WHERE TRUE");
        for scope in scopes {
            match scope {
                Scope::Approved => query.push(" AND appeals.approved_at IS NOT NULL"),
                Scope::Rejected => query.push(" AND appeals.rejected_at IS NOT NULL"),
                Scope::Pending => {
                    query.push(" AND appeals.approved_at IS NULL AND appeals.rejected_at IS NULL")
                }
            };
        }
        query.push(" ORDER BY appeals.id DESC");
        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

pub mod admin_status {
    use super::*;

    pub const KEYS: [&str; 2] = ["media", "report_id"];
    pub const IGNORED_PARAMS: [&str; 2] = ["page", "report_id"];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Scope {
        Media,
    }

    pub fn scope_for(key: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "media" => Ok(Scope::Media),
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();
        for (key, value) in params {
            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }
            if is_blank(value) {
                continue;
            }
            scopes.push(scope_for(key)?);
        }
        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        account_id: i64,
        params: &[(String, String)],
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let media = scopes.contains(&Scope::Media);
        let mut query = QueryBuilder::<Postgres>::new("SELECT statuses.id FROM statuses");
        if media {
            query
                .push(" INNER JOIN media_attachments ON media_attachments.status_id = statuses.id");
        }
        query
            .push(" WHERE statuses.account_id = ")
            .push_bind(account_id)
            .push(" AND statuses.deleted_at IS NULL AND statuses.visibility IN (0, 1)");
        if media {
            query
                .push(" AND media_attachments.account_id = ")
                .push_bind(account_id)
                .push(" GROUP BY statuses.id ORDER BY statuses.id DESC");
        } else {
            query.push(" ORDER BY statuses.id DESC");
        }
        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

pub mod admin_tag {
    use super::*;

    pub const KEYS: [&str; 3] = ["status", "name", "order"];
    pub const IGNORED_PARAMS: [&str; 1] = ["page"];

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Scope {
        Reviewed,
        ReviewRequested,
        Unreviewed,
        Trendable,
        NotTrendable,
        Usable,
        NotUsable,
        Name(String),
        Newest,
        Oldest,
    }

    pub fn scope_for(key: &str, value: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "status" => match value {
                "reviewed" => Ok(Scope::Reviewed),
                "review_requested" => Ok(Scope::ReviewRequested),
                "unreviewed" => Ok(Scope::Unreviewed),
                "trendable" => Ok(Scope::Trendable),
                "not_trendable" => Ok(Scope::NotTrendable),
                "usable" => Ok(Scope::Usable),
                "not_usable" => Ok(Scope::NotUsable),
                other => Err(InvalidParameter::unknown("status", other)),
            },
            "name" => Ok(Scope::Name(value.to_owned())),
            "order" => match value {
                "newest" => Ok(Scope::Newest),
                "oldest" => Ok(Scope::Oldest),
                other => Err(InvalidParameter::unknown("order", other)),
            },
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();
        for (key, value) in params {
            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }
            if is_blank(value) {
                continue;
            }
            scopes.push(scope_for(key, value)?);
        }
        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
        trendable_by_default: bool,
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query = QueryBuilder::<Postgres>::new("SELECT tags.id FROM tags WHERE TRUE");
        let mut order: Vec<&str> = Vec::new();

        for scope in scopes {
            match scope {
                Scope::Reviewed => {
                    query.push(" AND tags.reviewed_at IS NOT NULL");
                }
                Scope::ReviewRequested => {
                    query.push(
                        " AND tags.reviewed_at IS NULL AND tags.requested_review_at IS NOT NULL",
                    );
                }
                Scope::Unreviewed => {
                    query.push(" AND tags.reviewed_at IS NULL");
                }
                Scope::Trendable => {
                    if trendable_by_default {
                        query.push(" AND (tags.trendable = TRUE OR tags.trendable IS NULL)");
                    } else {
                        query.push(" AND tags.trendable = TRUE");
                    }
                }
                Scope::NotTrendable => {
                    query.push(" AND tags.trendable = FALSE");
                }
                Scope::Usable => {
                    query.push(" AND (tags.usable = TRUE OR tags.usable IS NULL)");
                }
                Scope::NotUsable => {
                    query.push(" AND tags.usable = FALSE");
                }
                Scope::Name(term) => {
                    let normalized = crate::models::tag::normalize_name(strip(&term));
                    let escaped = crate::models::application_record::sanitize_sql_like(&normalized);
                    query
                        .push(" AND lower(tags.name) LIKE lower(")
                        .push_bind(format!("{escaped}%"))
                        .push(") ESCAPE '\\'");
                    order.push("length(tags.name) ASC");
                    order.push("tags.name ASC");
                }
                Scope::Newest => order.push("tags.created_at DESC"),
                Scope::Oldest => order.push("tags.created_at ASC"),
            }
        }

        if !order.is_empty() {
            query.push(format!(" ORDER BY {}", order.join(", ")));
        }

        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

pub mod admin_action_log {
    use super::*;

    pub const KEYS: [&str; 5] = [
        "action_type",
        "account_id",
        "target_account_id",
        "target_domain",
        "target_tag",
    ];
    pub const IGNORED_PARAMS: [&str; 1] = ["page"];

    pub const INSTANCE_TARGET_TYPES: [&str; 4] = [
        "DomainBlock",
        "DomainAllow",
        "Instance",
        "UnavailableDomain",
    ];

    pub const ACTION_TYPE_MAP: [(&str, &str, &str); 72] = [
        ("approve_appeal", "Appeal", "approve"),
        ("reject_appeal", "Appeal", "reject"),
        ("assigned_to_self_report", "Report", "assigned_to_self"),
        ("change_email_user", "User", "change_email"),
        ("change_role_user", "User", "change_role"),
        ("confirm_user", "User", "confirm"),
        ("approve_user", "User", "approve"),
        ("reject_user", "User", "reject"),
        ("create_account_warning", "AccountWarning", "create"),
        ("create_announcement", "Announcement", "create"),
        ("create_custom_emoji", "CustomEmoji", "create"),
        ("create_domain_allow", "DomainAllow", "create"),
        ("create_domain_block", "DomainBlock", "create"),
        ("create_email_domain_block", "EmailDomainBlock", "create"),
        ("create_ip_block", "IpBlock", "create"),
        ("create_relay", "Relay", "create"),
        ("create_unavailable_domain", "UnavailableDomain", "create"),
        ("create_user_role", "UserRole", "create"),
        (
            "create_canonical_email_block",
            "CanonicalEmailBlock",
            "create",
        ),
        ("demote_user", "User", "demote"),
        ("destroy_account", "Account", "destroy"),
        ("destroy_announcement", "Announcement", "destroy"),
        ("destroy_collection", "Collection", "destroy"),
        ("destroy_custom_emoji", "CustomEmoji", "destroy"),
        ("destroy_domain_allow", "DomainAllow", "destroy"),
        ("destroy_domain_block", "DomainBlock", "destroy"),
        ("destroy_ip_block", "IpBlock", "destroy"),
        ("destroy_relay", "Relay", "destroy"),
        (
            "disable_sign_in_token_user",
            "User",
            "disable_sign_in_token",
        ),
        ("destroy_email_domain_block", "EmailDomainBlock", "destroy"),
        ("destroy_instance", "Instance", "destroy"),
        ("destroy_unavailable_domain", "UnavailableDomain", "destroy"),
        ("destroy_status", "Status", "destroy"),
        ("destroy_user_role", "UserRole", "destroy"),
        (
            "destroy_canonical_email_block",
            "CanonicalEmailBlock",
            "destroy",
        ),
        ("disable_2fa_user", "User", "disable_2fa"),
        ("disable_custom_emoji", "CustomEmoji", "disable"),
        ("disable_user", "User", "disable"),
        ("disable_relay", "Relay", "disable"),
        ("enable_custom_emoji", "CustomEmoji", "enable"),
        ("enable_user", "User", "enable"),
        ("enable_relay", "Relay", "enable"),
        ("enable_sign_in_token_user", "User", "enable_sign_in_token"),
        ("memorialize_account", "Account", "memorialize"),
        ("promote_user", "User", "promote"),
        ("publish_terms_of_service", "TermsOfService", "publish"),
        ("remove_avatar_user", "User", "remove_avatar"),
        ("remove_header_user", "User", "remove_header"),
        ("reopen_report", "Report", "reopen"),
        ("resend_user", "User", "resend"),
        ("reset_password_user", "User", "reset_password"),
        ("resolve_report", "Report", "resolve"),
        ("sensitive_account", "Account", "sensitive"),
        ("silence_account", "Account", "silence"),
        ("suspend_account", "Account", "suspend"),
        ("unassigned_report", "Report", "unassigned"),
        ("unsensitive_account", "Account", "unsensitive"),
        ("unsilence_account", "Account", "unsilence"),
        ("unsuspend_account", "Account", "unsuspend"),
        ("update_announcement", "Announcement", "update"),
        ("update_collection", "Collection", "update"),
        ("update_domain_block", "DomainBlock", "update"),
        ("update_custom_emoji", "CustomEmoji", "update"),
        ("update_report", "Report", "update"),
        ("update_status", "Status", "update"),
        ("update_user_role", "UserRole", "update"),
        ("update_ip_block", "IpBlock", "update"),
        ("unblock_email_account", "Account", "unblock_email"),
        ("update_tag", "Tag", "update"),
        ("create_username_block", "UsernameBlock", "create"),
        ("update_username_block", "UsernameBlock", "update"),
        ("destroy_username_block", "UsernameBlock", "destroy"),
    ];

    pub fn action_type(value: &str) -> Option<(&'static str, &'static str)> {
        ACTION_TYPE_MAP
            .iter()
            .find(|(name, _, _)| *name == value)
            .map(|(_, target_type, action)| (*target_type, *action))
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Scope {
        ActionType(Option<(&'static str, &'static str)>),
        AccountId(String),
        TargetAccountId(String),
        TargetDomain(String),
        TargetTag(String),
    }

    pub fn scope_for(key: &str, value: &str) -> Result<Scope, InvalidParameter> {
        match key {
            "action_type" => Ok(Scope::ActionType(action_type(value))),
            "account_id" => Ok(Scope::AccountId(value.to_owned())),
            "target_account_id" => Ok(Scope::TargetAccountId(value.to_owned())),
            "target_domain" => crate::vendor::addressable_host::normalize_domain(Some(value))
                .map(|domain| Scope::TargetDomain(domain.unwrap_or_default()))
                .map_err(|_| InvalidParameter::unknown("domain", value)),
            "target_tag" => Ok(Scope::TargetTag(value.to_owned())),
            other => Err(InvalidParameter::unknown("filter", other)),
        }
    }

    pub fn results(params: &[(String, String)]) -> Result<Vec<Scope>, InvalidParameter> {
        let mut scopes = Vec::new();
        for (key, value) in params {
            if IGNORED_PARAMS.contains(&key.as_str()) {
                continue;
            }
            if is_blank(value) {
                continue;
            }
            scopes.push(scope_for(key, strip(value))?);
        }
        Ok(scopes)
    }

    pub async fn execute(
        pool: &PgPool,
        params: &[(String, String)],
    ) -> Result<Vec<i64>, FilterExecutionError> {
        let scopes = results(params)?;
        let mut query = QueryBuilder::<Postgres>::new(
            "SELECT admin_action_logs.id FROM admin_action_logs WHERE TRUE",
        );
        for scope in scopes {
            match scope {
                Scope::ActionType(None) => {}
                Scope::ActionType(Some((target_type, action))) => {
                    query
                        .push(" AND admin_action_logs.target_type = ")
                        .push_bind(target_type)
                        .push(" AND admin_action_logs.action = ")
                        .push_bind(action);
                }
                Scope::AccountId(value) => {
                    query
                        .push(" AND admin_action_logs.account_id = ")
                        .push_bind(crate::vendor::ruby_coerce::to_i(&value));
                }
                Scope::TargetAccountId(value) => {
                    let id = crate::vendor::ruby_coerce::to_i(&value);
                    query
                        .push(
                            " AND ((admin_action_logs.target_type = 'Account' \
                             AND admin_action_logs.target_id = ",
                        )
                        .push_bind(id)
                        .push(
                            ") OR (admin_action_logs.target_type = 'User' \
                             AND admin_action_logs.target_id IN \
                             (SELECT users.id FROM users WHERE users.account_id = ",
                        )
                        .push_bind(id)
                        .push(")))");
                }
                Scope::TargetDomain(domain) => {
                    query
                        .push(" AND admin_action_logs.human_identifier = ")
                        .push_bind(domain)
                        .push(" AND admin_action_logs.target_type = ANY(")
                        .push_bind(
                            INSTANCE_TARGET_TYPES
                                .iter()
                                .map(|value| (*value).to_owned())
                                .collect::<Vec<String>>(),
                        )
                        .push(")");
                }
                Scope::TargetTag(tag) => {
                    query
                        .push(" AND admin_action_logs.human_identifier = ")
                        .push_bind(tag);
                }
            }
        }
        query.push(" ORDER BY admin_action_logs.id DESC");
        Ok(query.build_query_scalar::<i64>().fetch_all(pool).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn account_dispatch_and_order() {
        assert_eq!(
            account::results(&params(&[("origin", "local"), ("status", "active")])).unwrap(),
            [account::Scope::Local, account::Scope::StatusActive]
        );
        assert_eq!(
            account::results(&params(&[("status", "active"), ("origin", "local")])).unwrap(),
            [account::Scope::StatusActive, account::Scope::Local]
        );
    }

    #[test]
    fn a_domain_supersedes_a_remote_origin() {
        assert_eq!(
            account::results(&params(&[
                ("origin", "remote"),
                ("by_domain", "example.com")
            ]))
            .unwrap(),
            [account::Scope::ByDomain("example.com".into())]
        );
        assert_eq!(
            account::results(&params(&[
                ("origin", "local"),
                ("by_domain", "example.com")
            ]))
            .unwrap(),
            [
                account::Scope::Local,
                account::Scope::ByDomain("example.com".into())
            ]
        );
        assert_eq!(
            account::results(&params(&[("origin", "remote"), ("by_domain", "")])).unwrap(),
            [account::Scope::Remote]
        );
    }

    #[test]
    fn blank_values_are_skipped_before_dispatch() {
        assert_eq!(
            account::results(&params(&[("unknown_key", "")])).unwrap(),
            []
        );
        assert_eq!(account::results(&params(&[("status", "")])).unwrap(), []);
        assert!(account::results(&params(&[("unknown_key", "x")])).is_err());
    }

    #[test]
    fn values_are_stripped() {
        assert_eq!(
            account::scope_for("by_domain", "  example.com  ").unwrap(),
            account::Scope::ByDomain("example.com".into())
        );
        assert_eq!(
            account::scope_for("username", " @alice ").unwrap(),
            account::Scope::Username("alice".into())
        );
    }

    #[test]
    fn an_invalid_ip_matches_nothing_instead_of_raising() {
        assert_eq!(
            account::scope_for("ip", "not-an-ip").unwrap(),
            account::Scope::NoneForInvalidIp
        );
        assert_eq!(
            account::scope_for("ip", "192.0.2.1").unwrap(),
            account::Scope::Ip("192.0.2.1".into())
        );
        assert_eq!(
            account::scope_for("ip", "192.0.2.0/24").unwrap(),
            account::Scope::Ip("192.0.2.0/24".into())
        );
    }

    #[test]
    fn relationship_defaults_are_applied() {
        assert_eq!(
            relationship::results(&params(&[])).unwrap(),
            [
                relationship::Scope::Following,
                relationship::Scope::OrderRecentFollow
            ]
        );
    }

    #[test]
    fn the_relationship_is_applied_once_and_first() {
        let scopes =
            relationship::results(&params(&[("order", "active"), ("relationship", "mutual")]))
                .unwrap();

        assert_eq!(
            scopes,
            [
                relationship::Scope::Mutual,
                relationship::Scope::OrderActive
            ]
        );
    }

    #[test]
    fn unknown_values_raise_with_the_rails_message() {
        assert_eq!(
            account::results(&params(&[("origin", "bogus")])).unwrap_err(),
            InvalidParameter("Unknown origin: bogus".into())
        );
        assert_eq!(
            relationship::results(&params(&[("activity", "bogus")])).unwrap_err(),
            InvalidParameter("Unknown activity: bogus".into())
        );
    }

    #[test]
    fn invite_filter_rejects_page() {
        assert!(invite::results(&params(&[("page", "2")])).is_err());
        assert!(announcement::results(&params(&[("page", "2")]))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn usable_language_narrows_then_gives_up() {
        let available = ["en", "de", "zh", "pt"];

        assert_eq!(
            follow_recommendation::usable_language("en", &available),
            Some("en".into())
        );
        assert_eq!(
            follow_recommendation::usable_language("en-GB", &available),
            Some("en".into())
        );
        assert_eq!(
            follow_recommendation::usable_language("en_GB", &available),
            Some("en".into())
        );
        assert_eq!(
            follow_recommendation::usable_language("EN", &available),
            None
        );
        assert_eq!(
            follow_recommendation::usable_language("xx", &available),
            None
        );
        assert_eq!(
            follow_recommendation::usable_language("-", &available),
            None
        );
        assert_eq!(
            follow_recommendation::usable_language("-en", &available),
            None
        );
    }

    #[test]
    fn the_suppressed_branch_needs_an_exact_match() {
        use follow_recommendation::{branch, Branch};

        assert_eq!(branch(Some("suppressed")), Branch::Suppressed);
        assert_eq!(branch(Some("other")), Branch::Recommended);
        assert_eq!(branch(None), Branch::Recommended);
    }
}
