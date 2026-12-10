use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

use super::source::BASE_ACCOUNT_SCOPE;
use crate::error::AppResult;

pub const KEY: &str = "featured";

pub fn usernames_and_domains(
    setting: &str,
    local_domains: &[&str],
) -> Vec<(String, Option<String>)> {
    setting
        .split(',')
        .filter_map(|entry| {
            let entry = crate::vendor::ruby_string::strip(entry);
            let entry = entry.strip_prefix('@').unwrap_or(entry);
            let (username, domain) = match entry.split_once('@') {
                Some((username, domain)) => (username, Some(domain)),
                None => (entry, None),
            };
            let domain = domain.filter(|domain| {
                !local_domains
                    .iter()
                    .any(|local| local.eq_ignore_ascii_case(domain))
            });
            if is_blank(username) {
                return None;
            }
            Some((
                crate::vendor::ruby_string::downcase(username),
                domain.map(crate::vendor::ruby_string::downcase),
            ))
        })
        .collect()
}

pub fn is_enabled(setting: Option<&str>) -> bool {
    setting.is_some_and(|setting| !is_blank(setting))
}

pub async fn get(
    pool: &PgPool,
    account_id: i64,
    excluded_ids: &[i64],
    excluded_domains: &[String],
    setting: Option<&str>,
    local_domains: &[&str],
    limit: i64,
) -> AppResult<Vec<(i64, &'static str)>> {
    if !is_enabled(setting) {
        return Ok(Vec::new());
    }
    let pairs = usernames_and_domains(setting.unwrap_or_default(), local_domains);
    if pairs.is_empty() {
        return Ok(Vec::new());
    }

    let usernames: Vec<String> = pairs.iter().map(|(username, _)| username.clone()).collect();
    let domains: Vec<Option<String>> = pairs.iter().map(|(_, domain)| domain.clone()).collect();
    let sql = format!(
        "{BASE_ACCOUNT_SCOPE} AND EXISTS (\
           SELECT 1 FROM unnest($4::text[], $5::text[]) AS wanted(username, domain) \
           WHERE lower(accounts.username) = wanted.username \
             AND ((wanted.domain IS NULL AND lower(accounts.domain) IS NULL) \
                  OR lower(accounts.domain) = wanted.domain)) \
         ORDER BY accounts.id LIMIT $6"
    );

    Ok(sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(&*sql))
        .bind(account_id)
        .bind(excluded_ids)
        .bind(excluded_domains)
        .bind(&usernames)
        .bind(&domains)
        .bind(limit)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|id| (id, KEY))
        .collect())
}
