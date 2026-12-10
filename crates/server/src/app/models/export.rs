use serde_json::{json, Value};
use sqlx::PgPool;

use crate::app::lib::activitypub_tag_manager::{Target, Uris};
use crate::error::AppResult;
use crate::models::account;
use crate::models::custom_filter::{Action, FilterRecord};
use crate::models::status::StatusRow;
use crate::vendor::ruby_csv;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    account_id: i64,
    local_domain: String,
}

impl Export {
    pub fn new(account_id: i64, local_domain: impl Into<String>) -> Self {
        Self {
            account_id,
            local_domain: local_domain.into(),
        }
    }

    async fn status_uri(pool: &PgPool, uris: &Uris, status_id: i64) -> AppResult<Option<String>> {
        let Some(status) = StatusRow::find_by_id(pool, status_id).await? else {
            return Ok(None);
        };
        if status.deleted_at.is_some() {
            return Ok(None);
        }
        let author = account::find(pool, status.account_id).await?;
        Ok(uris.uri_for(&Target::Status(
            crate::app::lib::inline_renderer::status_ref(&status, &author, None),
        )))
    }

    pub async fn to_bookmarks_csv(&self, pool: &PgPool, uris: &Uris) -> AppResult<String> {
        let status_ids = sqlx::query_scalar::<_, i64>(
            "SELECT bookmarks.status_id FROM bookmarks \
             JOIN statuses ON statuses.id = bookmarks.status_id \
             WHERE bookmarks.account_id = $1 AND statuses.deleted_at IS NULL \
             ORDER BY bookmarks.id DESC",
        )
        .bind(self.account_id)
        .fetch_all(pool)
        .await?;
        let mut rows = Vec::with_capacity(status_ids.len());
        for status_id in status_ids {
            rows.push(vec![Self::status_uri(pool, uris, status_id).await?]);
        }
        Ok(ruby_csv::generate(&rows))
    }

    pub async fn to_blocked_accounts_csv(&self, pool: &PgPool) -> AppResult<String> {
        let accounts = sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT accounts.username, accounts.domain FROM blocks \
             JOIN accounts ON accounts.id = blocks.target_account_id \
             WHERE blocks.account_id = $1 ORDER BY blocks.id DESC",
        )
        .bind(self.account_id)
        .fetch_all(pool)
        .await?;
        Ok(ruby_csv::generate(
            &accounts
                .into_iter()
                .map(|(username, domain)| vec![Some(self.acct_parts(&username, domain.as_deref()))])
                .collect::<Vec<_>>(),
        ))
    }

    pub async fn to_muted_accounts_csv(&self, pool: &PgPool) -> AppResult<String> {
        let rows = sqlx::query_as::<_, (String, Option<String>, bool)>(
            "SELECT accounts.username, accounts.domain, mutes.hide_notifications \
             FROM mutes JOIN accounts ON accounts.id = mutes.target_account_id \
             WHERE mutes.account_id = $1 ORDER BY mutes.id DESC",
        )
        .bind(self.account_id)
        .fetch_all(pool)
        .await?;
        let mut csv = vec![vec![
            Some("Account address".to_owned()),
            Some("Hide notifications".to_owned()),
        ]];
        csv.extend(rows.into_iter().map(|(username, domain, hide)| {
            vec![
                Some(self.acct_parts(&username, domain.as_deref())),
                Some(hide.to_string()),
            ]
        }));
        Ok(ruby_csv::generate(&csv))
    }

    pub async fn to_following_accounts_csv(&self, pool: &PgPool) -> AppResult<String> {
        let rows = sqlx::query_as::<_, (String, Option<String>, bool, bool, Option<Vec<String>>)>(
            "SELECT accounts.username, accounts.domain, follows.show_reblogs, follows.notify, \
                    follows.languages \
             FROM follows JOIN accounts ON accounts.id = follows.target_account_id \
             WHERE follows.account_id = $1 ORDER BY follows.id DESC",
        )
        .bind(self.account_id)
        .fetch_all(pool)
        .await?;
        let mut csv = vec![vec![
            Some("Account address".to_owned()),
            Some("Show boosts".to_owned()),
            Some("Notify on new posts".to_owned()),
            Some("Languages".to_owned()),
        ]];
        csv.extend(
            rows.into_iter()
                .map(|(username, domain, show_reblogs, notify, languages)| {
                    vec![
                        Some(self.acct_parts(&username, domain.as_deref())),
                        Some(show_reblogs.to_string()),
                        Some(notify.to_string()),
                        languages.map(|languages| languages.join(", ")),
                    ]
                }),
        );
        Ok(ruby_csv::generate(&csv))
    }

    pub async fn to_lists_csv(&self, pool: &PgPool) -> AppResult<String> {
        let rows = sqlx::query_as::<_, (String, String, Option<String>)>(
            "SELECT lists.title, accounts.username, accounts.domain \
             FROM lists JOIN list_accounts ON list_accounts.list_id = lists.id \
             JOIN accounts ON accounts.id = list_accounts.account_id \
             WHERE lists.account_id = $1",
        )
        .bind(self.account_id)
        .fetch_all(pool)
        .await?;
        let csv = rows
            .into_iter()
            .map(|(title, username, domain)| {
                vec![
                    Some(title),
                    Some(self.acct_parts(&username, domain.as_deref())),
                ]
            })
            .collect::<Vec<_>>();
        Ok(ruby_csv::generate(&csv))
    }

    pub async fn to_blocked_domains_csv(&self, pool: &PgPool) -> AppResult<String> {
        let domains = sqlx::query_scalar::<_, String>(
            "SELECT domain FROM account_domain_blocks WHERE account_id = $1",
        )
        .bind(self.account_id)
        .fetch_all(pool)
        .await?;
        Ok(ruby_csv::generate(
            &domains
                .into_iter()
                .map(|domain| vec![Some(domain)])
                .collect::<Vec<_>>(),
        ))
    }

    pub async fn to_custom_filters_json(&self, pool: &PgPool, uris: &Uris) -> AppResult<String> {
        let mut filters = FilterRecord::for_account(pool, self.account_id).await?;
        filters.sort_by(|left, right| left.filter.phrase.cmp(&right.filter.phrase));
        let mut output = Vec::with_capacity(filters.len());
        for record in filters {
            let mut statuses = Vec::with_capacity(record.statuses.len());
            for status in &record.statuses {
                statuses.push(
                    match Self::status_uri(pool, uris, status.status_id).await? {
                        Some(uri) => Value::String(uri),
                        None => Value::Null,
                    },
                );
            }
            let expires_at = record
                .filter
                .expires_at
                .map(|time| time.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string());
            output.push(json!({
                "title": record.filter.phrase,
                "expires_at": expires_at,
                "context": record.filter.context,
                "action": Action::from_i32(record.filter.action).map(Action::name),
                "keywords_attributes": record.keywords.into_iter().map(|keyword| json!({
                    "keyword": keyword.keyword,
                    "whole_word": keyword.whole_word
                })).collect::<Vec<_>>(),
                "statuses": statuses
            }));
        }
        Ok(serde_json::to_string(&json!({ "custom_filters": output }))?)
    }

    fn acct_parts(&self, username: &str, domain: Option<&str>) -> String {
        format!("{username}@{}", domain.unwrap_or(&self.local_domain))
    }
}

#[cfg(test)]
mod tests {
    use super::Export;

    #[test]
    fn account_addresses_include_the_local_domain() {
        let export = Export::new(1, "local.example");
        assert_eq!(export.acct_parts("alice", None), "alice@local.example");
        assert_eq!(
            export.acct_parts("alice", Some("remote.example")),
            "alice@remote.example"
        );
    }
}
