use std::collections::HashSet;

use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::vendor::addressable_uri::Uri;
use crate::vendor::ruby_coerce;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
    #[error("resolution is not in days")]
    ResolutionIsNotDays,
    #[error("invalid exhausted-delivery date: {0}")]
    InvalidDate(String),
}

pub const THRESHOLD_DAYS: u32 = 7;
pub const THRESHOLD_MINUTES: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Days,
    Minutes,
}

impl Resolution {
    pub fn threshold(self) -> u32 {
        match self {
            Resolution::Days => THRESHOLD_DAYS,
            Resolution::Minutes => THRESHOLD_MINUTES,
        }
    }
}

pub fn host_for(url_or_host: &str) -> Option<String> {
    if url_or_host.starts_with("https://") || url_or_host.starts_with("http://") {
        Uri::parse_str(url_or_host)
            .ok()
            .and_then(|uri| uri.normalized_host())
    } else {
        Some(url_or_host.to_owned())
    }
}

pub fn exhausted_deliveries_key(host: &str) -> String {
    format!("exhausted_deliveries:{host}")
}

pub fn reached_failure_threshold(failures: u32, resolution: Resolution) -> bool {
    failures >= resolution.threshold()
}

pub fn failure_time(resolution: Resolution, now: DateTime<Utc>) -> String {
    match resolution {
        Resolution::Days => format!("{:04}{:02}{:02}", now.year(), now.month(), now.day()),
        Resolution::Minutes => format!(
            "{:04}{:02}{:02}{:02}{:02}",
            now.year(),
            now.month(),
            now.day(),
            now.hour(),
            now.minute()
        ),
    }
}

pub async fn failures(redis: &mut redis::aio::ConnectionManager, host: &str) -> Result<u32, Error> {
    Ok(redis.scard(exhausted_deliveries_key(host)).await?)
}

pub async fn track_failure(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    host: &str,
    resolution: Resolution,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    let key = exhausted_deliveries_key(host);
    let _: usize = redis.sadd(&key, failure_time(resolution, now)).await?;
    if failures(redis, host).await? >= resolution.threshold() {
        let _ =
            crate::models::unavailable_domain::UnavailableDomain::create(pool, redis, host).await?;
    }
    Ok(())
}

pub async fn clear_failures(
    redis: &mut redis::aio::ConnectionManager,
    host: &str,
) -> Result<(), Error> {
    let _: usize = redis.del(exhausted_deliveries_key(host)).await?;
    Ok(())
}

pub async fn track_success(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    host: &str,
) -> Result<(), Error> {
    clear_failures(redis, host).await?;
    if let Some(domain) =
        crate::models::unavailable_domain::UnavailableDomain::find_by_domain(pool, host).await?
    {
        domain.destroy(pool, redis).await?;
    }
    Ok(())
}

pub async fn available(pool: &PgPool, host: &str) -> Result<bool, Error> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM unavailable_domains WHERE domain = $1)")
            .bind(host)
            .fetch_one(pool)
            .await?;
    Ok(!exists)
}

pub async fn days(
    redis: &mut redis::aio::ConnectionManager,
    host: &str,
    resolution: Resolution,
) -> Result<u32, Error> {
    if resolution != Resolution::Days {
        return Err(Error::ResolutionIsNotDays);
    }
    failures(redis, host).await
}

pub async fn exhausted_deliveries_days(
    redis: &mut redis::aio::ConnectionManager,
    host: &str,
) -> Result<Vec<NaiveDate>, Error> {
    let members: Vec<String> = redis.smembers(exhausted_deliveries_key(host)).await?;
    let refs: Vec<&str> = members.iter().map(String::as_str).collect();
    parse_exhausted_dates(&refs)
        .into_iter()
        .map(|(year, month, day)| {
            NaiveDate::from_ymd_opt(year as i32, month as u32, day as u32)
                .ok_or_else(|| Error::InvalidDate(format!("{year:04}{month:02}{day:02}")))
        })
        .collect()
}

pub fn parse_exhausted_dates(members: &[&str]) -> Vec<(i64, i64, i64)> {
    let mut sorted: Vec<&str> = members.to_vec();
    sorted.sort_unstable();

    let mut out: Vec<(i64, i64, i64)> = Vec::new();
    for member in sorted {
        let year = ruby_coerce::to_i(slice(member, 0, 4));
        let month = ruby_coerce::to_i(slice(member, 4, 2));
        let day = ruby_coerce::to_i(slice(member, 6, 2));
        let date = (year, month, day);
        if !out.contains(&date) {
            out.push(date);
        }
    }
    out
}

fn slice(s: &str, start: usize, len: usize) -> &str {
    let bytes = s.as_bytes();
    if start > bytes.len() {
        return "";
    }
    let end = (start + len).min(bytes.len());
    &s[start..end]
}

pub fn without_unavailable<'a>(
    urls: &[&'a str],
    is_unavailable: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    urls.iter()
        .copied()
        .filter(
            |url| match Uri::parse_str(url).map(|uri| uri.normalized_host()) {
                Ok(Some(host)) => !is_unavailable(&host),
                Ok(None) => true,
                Err(_) => false,
            },
        )
        .collect()
}

pub async fn without_unavailable_from_db<'a>(
    pool: &PgPool,
    urls: &[&'a str],
) -> Result<Vec<&'a str>, Error> {
    let domains: Vec<String> = sqlx::query_scalar("SELECT domain FROM unavailable_domains")
        .fetch_all(pool)
        .await?;
    let domains: HashSet<String> = domains.into_iter().collect();
    Ok(without_unavailable(urls, |host| domains.contains(host)))
}

pub async fn warning_domains(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
) -> Result<Vec<String>, Error> {
    let prefix = exhausted_deliveries_key("");
    let keys: Vec<String> = redis.keys(exhausted_deliveries_key("*")).await?;
    let unavailable: HashSet<String> = sqlx::query_scalar("SELECT domain FROM unavailable_domains")
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
    Ok(keys
        .into_iter()
        .filter_map(|key| key.strip_prefix(&prefix).map(str::to_owned))
        .filter(|domain| !unavailable.contains(domain))
        .collect())
}

pub async fn warning_domains_map(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    domains: Option<Vec<String>>,
) -> Result<Vec<(String, u32)>, Error> {
    let supplied = domains.is_some();
    let domains = match domains {
        Some(domains) => domains,
        None => warning_domains(pool, redis).await?,
    };
    let unavailable: HashSet<String> = if supplied {
        sqlx::query_scalar("SELECT domain FROM unavailable_domains WHERE domain = ANY($1)")
            .bind(&domains)
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };
    let mut result = Vec::new();
    for domain in domains {
        if unavailable.contains(&domain) {
            continue;
        }
        let count = failures(redis, &domain).await?;
        if !supplied || count > 0 {
            result.push((domain, count));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_extraction() {
        assert_eq!(
            host_for("https://Example.COM/inbox").as_deref(),
            Some("example.com")
        );
        assert_eq!(host_for("example.com").as_deref(), Some("example.com"));
        assert_eq!(host_for("not a url").as_deref(), Some("not a url"));
        assert_eq!(
            host_for("https://exämple.com/x").as_deref(),
            Some("xn--exmple-cua.com")
        );
    }

    #[test]
    fn threshold() {
        assert!(!reached_failure_threshold(6, Resolution::Days));
        assert!(reached_failure_threshold(7, Resolution::Days));
        assert!(reached_failure_threshold(5, Resolution::Minutes));
    }

    #[test]
    fn date_parsing_sorts_and_dedupes() {
        assert_eq!(
            parse_exhausted_dates(&["20260721", "20260101", "20260721", "20251231"]),
            [(2025, 12, 31), (2026, 1, 1), (2026, 7, 21)]
        );
    }

    #[test]
    fn without_unavailable_filters_and_rejects_unparseable() {
        let urls = [
            "https://bad.example/i",
            "https://good.example/i",
            "http://",
            "example.com",
        ];
        let kept = without_unavailable(&urls, |host| host == "bad.example");
        assert_eq!(kept, ["https://good.example/i", "example.com"]);
    }
}
