use std::collections::{HashMap, HashSet};

use sqlx::PgPool;

use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestedAccount {
    pub id: i64,
    pub hide_collections: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct FamiliarFollowers {
    pub id: i64,
    pub accounts: Vec<crate::models::account::AccountRow>,
}

pub async fn load(
    pool: &PgPool,
    accounts: &[RequestedAccount],
    current_account_id: i64,
) -> AppResult<Vec<FamiliarFollowers>> {
    let target_ids: Vec<i64> = accounts.iter().map(|account| account.id).collect();
    let pairs = sqlx::query_as::<_, (i64, i64)>(
        "SELECT follower.target_account_id, follower.account_id \
         FROM follows follower \
         JOIN follows current_follow \
           ON current_follow.target_account_id = follower.account_id \
          AND current_follow.account_id = $2 \
         JOIN accounts familiar ON familiar.id = follower.account_id \
         WHERE follower.target_account_id = ANY($1) \
           AND COALESCE(familiar.hide_collections, false) = false",
    )
    .bind(&target_ids)
    .bind(current_account_id)
    .fetch_all(pool)
    .await?;
    let familiar_ids: Vec<i64> = pairs
        .iter()
        .map(|(_, account_id)| *account_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let familiar_accounts = if familiar_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as::<_, crate::models::account::AccountRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM accounts WHERE id = ANY($1)",
            crate::models::account::COLUMNS
        )))
        .bind(&familiar_ids)
        .fetch_all(pool)
        .await?
    };
    let account_map: HashMap<i64, crate::models::account::AccountRow> = familiar_accounts
        .into_iter()
        .map(|account| (account.id, account))
        .collect();
    let mut grouped: HashMap<i64, Vec<crate::models::account::AccountRow>> = HashMap::new();
    for (target_id, account_id) in pairs {
        if let Some(account) = account_map.get(&account_id) {
            grouped.entry(target_id).or_default().push(account.clone());
        }
    }
    Ok(accounts
        .iter()
        .map(|account| FamiliarFollowers {
            id: account.id,
            accounts: if account.hide_collections.unwrap_or(false) {
                Vec::new()
            } else {
                grouped.remove(&account.id).unwrap_or_default()
            },
        })
        .collect())
}
