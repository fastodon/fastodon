use chrono::NaiveDateTime;
use deadpool_postgres::GenericClient;

use crate::channels::{placeholders, FeedAccess, FeedKind};
use crate::errors::StreamingError;
use crate::filters::CustomFilterRow;

pub const ACCOUNT_FROM_TOKEN_SQL: &str = "SELECT oauth_access_tokens.id, oauth_access_tokens.resource_owner_id, users.account_id, users.chosen_languages, oauth_access_tokens.scopes, COALESCE(user_roles.permissions, 0) AS permissions FROM oauth_access_tokens INNER JOIN users ON oauth_access_tokens.resource_owner_id = users.id INNER JOIN accounts ON accounts.id = users.account_id LEFT OUTER JOIN user_roles ON user_roles.id = users.role_id WHERE oauth_access_tokens.token = $1 AND oauth_access_tokens.revoked_at IS NULL AND users.disabled IS FALSE AND accounts.suspended_at IS NULL LIMIT 1";

pub const AUTHORIZE_LIST_ACCESS_SQL: &str =
    "SELECT id, account_id FROM lists WHERE id = $1 AND account_id = $2 LIMIT 1";

pub const FEED_ACCESS_SETTINGS_SQL: &str = "SELECT var, value FROM settings WHERE var IN ($1, $2)";

pub const DOMAIN_BLOCK_SQL: &str =
    "SELECT 1 FROM account_domain_blocks WHERE account_id = $1 AND domain = $2";

pub const CUSTOM_FILTERS_SQL: &str = "SELECT filter.id AS id, filter.phrase AS title, filter.context AS context, filter.expires_at AS expires_at, filter.action AS filter_action, keyword.keyword AS keyword, keyword.whole_word AS whole_word FROM custom_filter_keywords keyword JOIN custom_filters filter ON keyword.custom_filter_id = filter.id WHERE filter.account_id = $1 AND (filter.expires_at IS NULL OR filter.expires_at > NOW())";

pub fn blocks_and_mutes_sql(target_account_count: usize) -> String {
    let targets = placeholders(target_account_count, 2);

    format!(
        "SELECT 1
                        FROM blocks
                        WHERE (account_id = $1 AND target_account_id IN ({targets}))
                           OR (account_id = $2 AND target_account_id = $1)
                        UNION
                        SELECT 1
                        FROM mutes
                        WHERE account_id = $1
                          AND target_account_id IN ({targets})"
    )
}

async fn prepare<C: GenericClient>(
    client: &C,
    sql: &str,
) -> Result<tokio_postgres::Statement, StreamingError> {
    client
        .prepare_cached(sql)
        .await
        .map_err(|err| StreamingError::Internal(format!("Database error: {err}")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAccount {
    pub access_token_id: String,
    pub scopes: Vec<String>,
    pub account_id: String,
    pub chosen_languages: Option<Vec<String>>,
    pub permissions: u64,
}

pub async fn account_from_token<C: GenericClient>(
    client: &C,
    token: &str,
) -> Result<ResolvedAccount, StreamingError> {
    tracing::debug!(text = ACCOUNT_FROM_TOKEN_SQL, values = ?["[Redacted]"], "PostgreSQL query");
    let rows = client
        .query(&prepare(client, ACCOUNT_FROM_TOKEN_SQL).await?, &[&token])
        .await
        .map_err(|err| StreamingError::Internal(format!("Database error: {err}")))?;

    let Some(row) = rows.first() else {
        return Err(StreamingError::Authentication(
            "Invalid access token".to_string(),
        ));
    };

    let access_token_id: i64 = row.get("id");
    let account_id: i64 = row.get("account_id");
    let scopes: String = row.get("scopes");
    let chosen_languages: Option<Vec<String>> = row.get("chosen_languages");
    let permissions: i64 = row.get("permissions");

    Ok(ResolvedAccount {
        access_token_id: access_token_id.to_string(),
        scopes: scopes.split(' ').map(String::from).collect(),
        account_id: account_id.to_string(),
        chosen_languages,
        permissions: permissions as u64,
    })
}

pub async fn authorize_list_access<C: GenericClient>(
    client: &C,
    list_id: i64,
    account_id: i64,
) -> Result<(), StreamingError> {
    tracing::debug!(
        text = AUTHORIZE_LIST_ACCESS_SQL,
        ?list_id,
        ?account_id,
        "PostgreSQL query"
    );
    let rows = client
        .query(
            &prepare(client, AUTHORIZE_LIST_ACCESS_SQL).await?,
            &[&list_id, &account_id],
        )
        .await
        .map_err(|err| StreamingError::Internal(format!("Database error: {err}")))?;

    if rows.is_empty() {
        return Err(StreamingError::Authentication("List not found".to_string()));
    }

    Ok(())
}

pub async fn feed_access_settings<C: GenericClient>(
    client: &C,
    kind: FeedKind,
) -> Result<FeedAccess, StreamingError> {
    let (local_var, remote_var) = kind.setting_vars();
    tracing::debug!(
        text = FEED_ACCESS_SETTINGS_SQL,
        local_var,
        remote_var,
        "PostgreSQL query"
    );

    let rows = client
        .query(
            &prepare(client, FEED_ACCESS_SETTINGS_SQL).await?,
            &[&local_var, &remote_var],
        )
        .await
        .map_err(|err| StreamingError::Internal(format!("Database error: {err}")))?;

    let rows: Vec<(String, String)> = rows
        .iter()
        .map(|row| {
            let var: String = row.get("var");
            let value: Option<String> = row.get("value");
            (var, value.unwrap_or_default())
        })
        .collect();

    Ok(crate::channels::feed_access_from_rows(kind, &rows))
}

pub async fn is_blocked_or_muted<C: GenericClient>(
    client: &C,
    account_id: i64,
    status_account_id: i64,
    target_account_ids: &[i64],
) -> Result<bool, StreamingError> {
    let sql = blocks_and_mutes_sql(target_account_ids.len());

    let mut params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        vec![&account_id, &status_account_id];
    params.extend(
        target_account_ids
            .iter()
            .map(|id| id as &(dyn tokio_postgres::types::ToSql + Sync)),
    );

    tracing::debug!(text = %sql, ?account_id, ?status_account_id, ?target_account_ids, "PostgreSQL query");

    let rows = client
        .query(&prepare(client, &sql).await?, &params)
        .await
        .map_err(|err| StreamingError::Internal(format!("Database error: {err}")))?;

    Ok(!rows.is_empty())
}

pub async fn is_domain_blocked<C: GenericClient>(
    client: &C,
    account_id: i64,
    domain: &str,
) -> Result<bool, StreamingError> {
    tracing::debug!(
        text = DOMAIN_BLOCK_SQL,
        ?account_id,
        domain,
        "PostgreSQL query"
    );
    let rows = client
        .query(
            &prepare(client, DOMAIN_BLOCK_SQL).await?,
            &[&account_id, &domain],
        )
        .await
        .map_err(|err| StreamingError::Internal(format!("Database error: {err}")))?;

    Ok(!rows.is_empty())
}

pub async fn custom_filters<C: GenericClient>(
    client: &C,
    account_id: i64,
) -> Result<Vec<CustomFilterRow>, StreamingError> {
    tracing::debug!(text = CUSTOM_FILTERS_SQL, ?account_id, "PostgreSQL query");
    let rows = client
        .query(&prepare(client, CUSTOM_FILTERS_SQL).await?, &[&account_id])
        .await
        .map_err(|err| StreamingError::Internal(format!("Database error: {err}")))?;

    Ok(rows
        .iter()
        .map(|row| {
            let id: i64 = row.get("id");
            let expires_at: Option<NaiveDateTime> = row.get("expires_at");
            let filter_action: i32 = row.get("filter_action");

            CustomFilterRow {
                id: id.to_string(),
                title: row.get("title"),
                context: row.get("context"),
                expires_at,
                filter_action: filter_action as i64,
                keyword: row.get("keyword"),
                whole_word: row.get("whole_word"),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_query_scales_with_the_target_count() {
        let sql = blocks_and_mutes_sql(3);
        assert!(sql.contains("target_account_id IN ($3, $4, $5)"));
        assert_eq!(sql.matches("($3, $4, $5)").count(), 2);
        assert!(sql.contains("UNION"));
    }

    #[test]
    fn blocks_query_with_a_single_target() {
        let sql = blocks_and_mutes_sql(1);
        assert!(sql.contains("target_account_id IN ($3)"));
    }
}
