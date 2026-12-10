use crate::vendor::ruby_string::is_blank;
use std::collections::HashSet;

use serde_json::Value;

use crate::app::helpers::json_ld_helper::present;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::Visibility;

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub payload: String,
    pub signature_account_id: Option<i64>,
    pub inboxes: Vec<String>,
}

pub fn forwardable(json: &Value, visibility: i32) -> bool {
    (json.get("signature").is_some_and(present) || json.get("proof").is_some_and(present))
        && Visibility::from_i32(visibility).is_some_and(Visibility::is_distributable)
}

pub async fn plan(
    pool: &PgPool,
    sending_account_id: i64,
    json: &Value,
    status_id: i64,
) -> AppResult<Plan> {
    let row: (i32, Option<i64>) =
        sqlx::query_as("SELECT visibility,in_reply_to_id FROM statuses WHERE id=$1")
            .bind(status_id)
            .fetch_one(pool)
            .await?;
    let thread_account_id = match row.1 {
        Some(thread_id) => {
            sqlx::query_scalar(
                "SELECT statuses.account_id FROM statuses \
                 JOIN accounts ON accounts.id=statuses.account_id \
                 WHERE statuses.id=$1 AND statuses.deleted_at IS NULL \
                   AND accounts.domain IS NULL",
            )
            .bind(thread_id)
            .fetch_optional(pool)
            .await?
        }
        None => None,
    };
    let reblogged_by: Vec<i64> = sqlx::query_scalar(
        "SELECT statuses.account_id FROM statuses \
         JOIN accounts ON accounts.id=statuses.account_id \
         WHERE statuses.reblog_of_id=$1 AND statuses.deleted_at IS NULL \
           AND accounts.domain IS NULL ORDER BY statuses.id DESC",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?;
    let quoted_by: Vec<i64> = sqlx::query_scalar(
        "SELECT quotes.account_id FROM quotes \
         JOIN accounts ON accounts.id=quotes.account_id \
         WHERE quotes.quoted_status_id=$1 AND accounts.domain IS NULL",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?;
    let mut shared_by = reblogged_by;
    shared_by.extend(quoted_by);
    let signature_account_id = thread_account_id.or_else(|| shared_by.first().copied());

    let shared_follower_ids: Vec<i64> = if shared_by.is_empty() {
        Vec::new()
    } else {
        sqlx::query_scalar("SELECT account_id FROM follows WHERE target_account_id=ANY($1)")
            .bind(&shared_by)
            .fetch_all(pool)
            .await?
    };
    let mut inboxes =
        super::super::account_reach_finder::account_inboxes(pool, &shared_follower_ids).await?;
    if let Some(thread_account_id) = thread_account_id {
        let replied_follower_ids: Vec<i64> =
            sqlx::query_scalar("SELECT account_id FROM follows WHERE target_account_id=$1")
                .bind(thread_account_id)
                .fetch_all(pool)
                .await?;
        inboxes.extend(
            super::super::account_reach_finder::account_inboxes(pool, &replied_follower_ids)
                .await?,
        );
    }
    let sender: (String, String) =
        sqlx::query_as("SELECT inbox_url,shared_inbox_url FROM accounts WHERE id=$1")
            .bind(sending_account_id)
            .fetch_one(pool)
            .await?;
    let sender_inbox = if is_blank(&sender.1) {
        sender.0
    } else {
        sender.1
    };
    inboxes.retain(|inbox| inbox != &sender_inbox);

    Ok(Plan {
        payload: serde_json::to_string(json)?,
        signature_account_id,
        inboxes: deduplicate(inboxes),
    })
}

pub async fn forward(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    sending_account_id: i64,
    json: &Value,
    status_id: i64,
) -> AppResult<Vec<Option<String>>> {
    let plan = plan(pool, sending_account_id, json, status_id).await?;
    Ok(crate::app::workers::perform_bulk_unlimited(
        redis,
        crate::app::workers::activitypub_low_priority_delivery(),
        &delivery_arguments(&plan),
    )
    .await?)
}

pub async fn forward_if_forwardable(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    sending_account_id: i64,
    json: &Value,
    status_id: i64,
    visibility: i32,
) -> AppResult<Vec<Option<String>>> {
    if !forwardable(json, visibility) {
        return Ok(Vec::new());
    }
    forward(pool, redis, sending_account_id, json, status_id).await
}

pub fn delivery_arguments(plan: &Plan) -> Vec<Vec<Value>> {
    plan.inboxes
        .iter()
        .map(|inbox| {
            vec![
                Value::from(plan.payload.clone()),
                plan.signature_account_id.map_or(Value::Null, Value::from),
                Value::from(inbox.clone()),
            ]
        })
        .collect()
}

fn deduplicate(inboxes: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    inboxes
        .into_iter()
        .filter(|inbox| seen.insert(inbox.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn forwardable_matches_present_and_distributable() {
        for signature in [
            Value::Null,
            Value::Bool(false),
            Value::String(String::new()),
            Value::String(" \n".to_owned()),
            json!([]),
            json!({}),
        ] {
            assert!(!forwardable(&json!({ "signature": signature }), 0));
        }
        for signature in [
            Value::Bool(true),
            Value::from(0),
            Value::from("x"),
            json!([1]),
            json!({ "type": "RsaSignature2017" }),
        ] {
            assert!(forwardable(&json!({ "signature": signature }), 0));
            assert!(forwardable(&json!({ "signature": signature }), 1));
            assert!(!forwardable(&json!({ "signature": signature }), 2));
        }
        assert!(!forwardable(&json!({}), 0));
    }

    #[test]
    fn delivery_arguments_keep_the_worker_argument_order() {
        let plan = Plan {
            payload: "{\"type\":\"Create\"}".to_owned(),
            signature_account_id: Some(7),
            inboxes: vec!["https://one.example/inbox".to_owned()],
        };
        let items = delivery_arguments(&plan);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0],
            vec![
                Value::from("{\"type\":\"Create\"}"),
                Value::from(7),
                Value::from("https://one.example/inbox")
            ]
        );
    }
}
