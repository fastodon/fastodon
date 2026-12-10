use std::net::IpAddr;

use chrono::{Duration, NaiveDateTime};
use sqlx::{FromRow, PgPool};

use crate::config::routes::Routes;
use crate::error::{AppError, AppResult};
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::vendor::cidr::Cidr;
use crate::vendor::ruby_datetime::{localized_datetime, localized_today};

#[derive(Debug, Clone, FromRow)]
pub struct DashboardAccount {
    pub domain: Option<String>,
    pub suspended_at: Option<NaiveDateTime>,
    pub user_id: Option<i64>,
    pub user_current_sign_in_at: Option<NaiveDateTime>,
    pub user_approved: Option<bool>,
    pub user_created_at: Option<NaiveDateTime>,
    pub last_status_at: Option<NaiveDateTime>,
}

impl DashboardAccount {
    pub async fn load(pool: &PgPool, account_id: i64) -> AppResult<Self> {
        sqlx::query_as(
            "SELECT accounts.domain, accounts.suspended_at, users.id AS user_id, \
                    users.current_sign_in_at AS user_current_sign_in_at, \
                    users.approved AS user_approved, users.created_at AS user_created_at, \
                    account_stats.last_status_at \
             FROM accounts \
             LEFT JOIN users ON users.account_id = accounts.id \
             LEFT JOIN account_stats ON account_stats.account_id = accounts.id \
             WHERE accounts.id = $1",
        )
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }
}

pub async fn relevant_account_ip(
    pool: &PgPool,
    account_id: i64,
    ip_query: &str,
    routes: &Routes,
) -> AppResult<String> {
    let ips: Vec<String> = sqlx::query_scalar(
        "SELECT host(user_ips.ip) \
         FROM user_ips \
         JOIN users ON users.id = user_ips.user_id \
         WHERE users.account_id = $1 AND user_ips.ip IS NOT NULL",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    Ok(render_relevant_ip(&ips, ip_query, routes))
}

fn render_relevant_ip(ips: &[String], ip_query: &str, routes: &Routes) -> String {
    let matched = Cidr::parse(ip_query)
        .ok()
        .and_then(|query| {
            ips.iter()
                .find(|ip| ip.parse::<IpAddr>().is_ok_and(|ip| query.contains(ip)))
        })
        .or_else(|| ips.first());
    let Some(ip) = matched else {
        return "-".to_owned();
    };
    action_view::link_to(
        Some(&Content::text(ip)),
        &routes.admin_accounts_path(Some(ip)),
        &[],
    )
}

pub fn date_range(first: NaiveDateTime, last: NaiveDateTime, locale: &str) -> String {
    format!(
        "{} - {}",
        localized_datetime(first, locale),
        localized_datetime(last, locale)
    )
}

pub fn relevant_account_timestamp(
    account: &DashboardAccount,
    now: NaiveDateTime,
    locale: &str,
) -> String {
    let (timestamp, exact) = if let Some(timestamp) = account.user_current_sign_in_at {
        (Some(timestamp), timestamp < now - Duration::hours(24))
    } else if account.user_approved == Some(false) {
        (account.user_created_at, true)
    } else if account.suspended_at.is_some()
        && account.domain.is_none()
        && account.user_id.is_none()
    {
        (account.suspended_at, true)
    } else if account.last_status_at.is_some() {
        (account.last_status_at, true)
    } else {
        (None, false)
    };
    let Some(timestamp) = timestamp else {
        return "-".to_owned();
    };
    if !exact {
        return localized_today(locale).to_owned();
    }
    let localized = localized_datetime(timestamp, locale);
    action_view::content_tag(
        "time",
        Some(&Content::text(&localized)),
        &[
            ("class".to_owned(), AttrValue::str("time-ago")),
            (
                "datetime".to_owned(),
                AttrValue::str(timestamp.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()),
            ),
            ("title".to_owned(), AttrValue::str(localized)),
        ],
    )
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    fn timestamp(day: u32, hour: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2025, 12, day)
            .unwrap()
            .and_hms_opt(hour, 34, 56)
            .unwrap()
    }

    fn account() -> DashboardAccount {
        DashboardAccount {
            domain: None,
            suspended_at: None,
            user_id: Some(1),
            user_current_sign_in_at: None,
            user_approved: Some(true),
            user_created_at: Some(timestamp(1, 12)),
            last_status_at: None,
        }
    }

    #[test]
    fn dashboard_values_follow_the_upstream_helper_branches() {
        let routes = Routes::new("example.com", true);
        assert_eq!(
            render_relevant_ip(
                &["192.0.2.1".to_owned(), "2001:db8::1".to_owned()],
                "2001:db8::/32",
                &routes
            ),
            "<a href=\"/admin/accounts?ip=2001%3Adb8%3A%3A1\">2001:db8::1</a>"
        );
        assert_eq!(
            render_relevant_ip(&["192.0.2.1".to_owned()], "192.0.2.1/99", &routes),
            "<a href=\"/admin/accounts?ip=192.0.2.1\">192.0.2.1</a>"
        );
        assert_eq!(render_relevant_ip(&[], "invalid", &routes), "-");
        assert_eq!(
            date_range(timestamp(1, 12), timestamp(2, 13), "en"),
            "Dec 01, 2025, 12:34 - Dec 02, 2025, 13:34"
        );

        let now = timestamp(3, 12);
        let mut facts = account();
        facts.user_current_sign_in_at = Some(timestamp(1, 12));
        assert_eq!(
            relevant_account_timestamp(&facts, now, "en"),
            "<time class=\"time-ago\" datetime=\"2025-12-01T12:34:56+00:00\" title=\"Dec 01, 2025, 12:34\">Dec 01, 2025, 12:34</time>"
        );
        facts.user_current_sign_in_at = Some(timestamp(3, 2));
        assert_eq!(relevant_account_timestamp(&facts, now, "en"), "today");
        facts.user_current_sign_in_at = None;
        facts.user_approved = Some(false);
        assert!(relevant_account_timestamp(&facts, now, "en").contains("Dec 01, 2025, 12:34"));
        facts.user_approved = Some(true);
        facts.last_status_at = Some(timestamp(2, 12));
        assert!(relevant_account_timestamp(&facts, now, "en").contains("Dec 02, 2025, 12:34"));
        facts.last_status_at = None;
        assert_eq!(relevant_account_timestamp(&facts, now, "en"), "-");
    }
}
