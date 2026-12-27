use chrono::NaiveDateTime;
use sqlx::{PgExecutor, Row};

use crate::channels::{FeedAccess, FeedKind};
use crate::database::database_error;
use crate::errors::StreamingError;
use crate::filters::CustomFilterRow;

pub const ACCOUNT_FROM_TOKEN_SQL: &str = "SELECT oauth_access_tokens.id, oauth_access_tokens.resource_owner_id, users.account_id, users.chosen_languages, oauth_access_tokens.scopes, COALESCE(user_roles.permissions, 0) AS permissions FROM oauth_access_tokens INNER JOIN users ON oauth_access_tokens.resource_owner_id = users.id INNER JOIN accounts ON accounts.id = users.account_id LEFT OUTER JOIN user_roles ON user_roles.id = users.role_id WHERE oauth_access_tokens.token = $1 AND oauth_access_tokens.revoked_at IS NULL AND users.disabled IS FALSE AND accounts.suspended_at IS NULL LIMIT 1";

pub const AUTHORIZE_LIST_ACCESS_SQL: &str =
    "SELECT id, account_id FROM lists WHERE id = $1 AND account_id = $2 LIMIT 1";

pub const FEED_ACCESS_SETTINGS_SQL: &str = "SELECT var, value FROM settings WHERE var IN ($1, $2)";

pub const CUSTOM_FILTERS_SQL: &str = "SELECT filter.id AS id, filter.phrase AS title, filter.context AS context, filter.expires_at AS expires_at, filter.action AS filter_action, keyword.keyword AS keyword, keyword.whole_word AS whole_word FROM custom_filter_keywords keyword JOIN custom_filters filter ON keyword.custom_filter_id = filter.id WHERE filter.account_id = $1 AND (filter.expires_at IS NULL OR filter.expires_at > NOW())";

/// The block and mute check and the domain block check of `streaming/index.js`, in one query:
/// the account blocks or mutes any of `$3` or is blocked by `$2`, or blocks the domain `$4`.
pub const HIDDEN_SQL: &str = "SELECT (cardinality($3::bigint[]) > 0 AND (EXISTS (SELECT 1 FROM blocks WHERE (account_id = $1 AND target_account_id = ANY($3)) OR (account_id = $2 AND target_account_id = $1)) OR EXISTS (SELECT 1 FROM mutes WHERE account_id = $1 AND target_account_id = ANY($3)))) OR ($4::text IS NOT NULL AND EXISTS (SELECT 1 FROM account_domain_blocks WHERE account_id = $1 AND domain = $4))";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAccount {
    pub access_token_id: String,
    pub scopes: Vec<String>,
    pub account_id: String,
    pub chosen_languages: Option<Vec<String>>,
    pub permissions: u64,
}

pub async fn account_from_token<'c>(
    db: impl PgExecutor<'c>,
    token: &str,
) -> Result<ResolvedAccount, StreamingError> {
    tracing::debug!(text = ACCOUNT_FROM_TOKEN_SQL, values = ?["[Redacted]"], "PostgreSQL query");
    let row = sqlx::query(ACCOUNT_FROM_TOKEN_SQL)
        .bind(token)
        .fetch_optional(db)
        .await
        .map_err(database_error)?;

    let Some(row) = row else {
        return Err(StreamingError::Authentication(
            "Invalid access token".to_string(),
        ));
    };

    let access_token_id: i64 = row.try_get("id").map_err(database_error)?;
    let account_id: i64 = row.try_get("account_id").map_err(database_error)?;
    let scopes: String = row.try_get("scopes").map_err(database_error)?;
    let chosen_languages: Option<Vec<String>> =
        row.try_get("chosen_languages").map_err(database_error)?;
    let permissions: i64 = row.try_get("permissions").map_err(database_error)?;

    Ok(ResolvedAccount {
        access_token_id: access_token_id.to_string(),
        scopes: scopes.split(' ').map(String::from).collect(),
        account_id: account_id.to_string(),
        chosen_languages,
        permissions: permissions as u64,
    })
}

pub async fn authorize_list_access<'c>(
    db: impl PgExecutor<'c>,
    list_id: i64,
    account_id: i64,
) -> Result<(), StreamingError> {
    tracing::debug!(
        text = AUTHORIZE_LIST_ACCESS_SQL,
        ?list_id,
        ?account_id,
        "PostgreSQL query"
    );
    let row = sqlx::query(AUTHORIZE_LIST_ACCESS_SQL)
        .bind(list_id)
        .bind(account_id)
        .fetch_optional(db)
        .await
        .map_err(database_error)?;

    if row.is_none() {
        return Err(StreamingError::Authentication("List not found".to_string()));
    }

    Ok(())
}

pub async fn feed_access_settings<'c>(
    db: impl PgExecutor<'c>,
    kind: FeedKind,
) -> Result<FeedAccess, StreamingError> {
    let (local_var, remote_var) = kind.setting_vars();
    tracing::debug!(
        text = FEED_ACCESS_SETTINGS_SQL,
        local_var,
        remote_var,
        "PostgreSQL query"
    );

    let rows = sqlx::query(FEED_ACCESS_SETTINGS_SQL)
        .bind(local_var)
        .bind(remote_var)
        .fetch_all(db)
        .await
        .map_err(database_error)?;

    let rows = rows
        .iter()
        .map(|row| {
            let var: String = row.try_get("var")?;
            let value: Option<String> = row.try_get("value")?;
            Ok((var, value.unwrap_or_default()))
        })
        .collect::<Result<Vec<(String, String)>, sqlx::Error>>()
        .map_err(database_error)?;

    Ok(crate::channels::feed_access_from_rows(kind, &rows))
}

/// Whether a message about `target_account_ids` (by `status_account_id`) or from `domain` is
/// hidden from `account_id`.
pub async fn is_hidden<'c>(
    db: impl PgExecutor<'c>,
    account_id: i64,
    status_account_id: i64,
    target_account_ids: &[i64],
    domain: Option<&str>,
) -> Result<bool, StreamingError> {
    tracing::debug!(
        text = HIDDEN_SQL,
        ?account_id,
        ?status_account_id,
        ?target_account_ids,
        ?domain,
        "PostgreSQL query"
    );
    sqlx::query_scalar(HIDDEN_SQL)
        .bind(account_id)
        .bind(status_account_id)
        .bind(target_account_ids)
        .bind(domain)
        .fetch_one(db)
        .await
        .map_err(database_error)
}

pub async fn is_blocked_or_muted<'c>(
    db: impl PgExecutor<'c>,
    account_id: i64,
    status_account_id: i64,
    target_account_ids: &[i64],
) -> Result<bool, StreamingError> {
    is_hidden(db, account_id, status_account_id, target_account_ids, None).await
}

pub async fn is_domain_blocked<'c>(
    db: impl PgExecutor<'c>,
    account_id: i64,
    domain: &str,
) -> Result<bool, StreamingError> {
    is_hidden(db, account_id, 0, &[], Some(domain)).await
}

pub async fn custom_filters<'c>(
    db: impl PgExecutor<'c>,
    account_id: i64,
) -> Result<Vec<CustomFilterRow>, StreamingError> {
    tracing::debug!(text = CUSTOM_FILTERS_SQL, ?account_id, "PostgreSQL query");
    let rows = sqlx::query(CUSTOM_FILTERS_SQL)
        .bind(account_id)
        .fetch_all(db)
        .await
        .map_err(database_error)?;

    rows.iter()
        .map(|row| {
            let id: i64 = row.try_get("id")?;
            let expires_at: Option<NaiveDateTime> = row.try_get("expires_at")?;
            let filter_action: i32 = row.try_get("filter_action")?;

            Ok(CustomFilterRow {
                id: id.to_string(),
                title: row.try_get("title")?,
                context: row.try_get("context")?,
                expires_at,
                filter_action: i64::from(filter_action),
                keyword: row.try_get("keyword")?,
                whole_word: row.try_get("whole_word")?,
            })
        })
        .collect::<Result<_, sqlx::Error>>()
        .map_err(database_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_query_checks_every_target_in_blocks_and_mutes() {
        assert_eq!(HIDDEN_SQL.matches("target_account_id = ANY($3)").count(), 2);
        assert!(HIDDEN_SQL.contains("(account_id = $2 AND target_account_id = $1)"));
    }

    #[test]
    fn hidden_query_checks_the_domain_only_when_given() {
        assert!(HIDDEN_SQL.contains("$4::text IS NOT NULL AND EXISTS"));
        assert!(HIDDEN_SQL.contains("cardinality($3::bigint[]) > 0"));
    }
}
