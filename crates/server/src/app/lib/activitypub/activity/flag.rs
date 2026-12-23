use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use super::Activity;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::app::services::report_service::{self, Options};
use crate::error::AppResult;
use crate::models::account;

pub const COMMENT_SIZE_LIMIT: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Skipped,
    Reported(Vec<i64>),
}

pub async fn perform(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_manager: &TagManager,
    ostatus: &OStatusTagManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<Outcome> {
    let account = account::find(pool, activity.account().id).await?;

    if crate::models::domain_block::rejects_reports_db(pool, account.domain.as_deref()).await? {
        return Ok(Outcome::Skipped);
    }

    let uris = object_uris(activity);

    let mut target_account_ids = Vec::new();
    for uri in &uris {
        if let Some(id) = activity
            .account_from_uri(pool, Some(uri), tag_manager, ostatus)
            .await?
        {
            target_account_ids.push(id);
        }
    }

    let mut statuses: Vec<(i64, i64, Option<i64>)> = Vec::new();
    for uri in &uris {
        let Some(status_id) = activity
            .status_from_uri(pool, Some(uri), tag_manager, ostatus)
            .await?
        else {
            continue;
        };
        let row: (i64, Option<i64>) =
            sqlx::query_as("SELECT account_id, in_reply_to_account_id FROM statuses WHERE id = $1")
                .bind(status_id)
                .fetch_one(pool)
                .await?;
        statuses.push((status_id, row.0, row.1));
    }

    let mut collections: Vec<(i64, i64)> = Vec::new();
    for uri in &uris {
        let Some(collection_id) = activity
            .collection_from_uri(pool, Some(uri), tag_manager, ostatus)
            .await?
        else {
            continue;
        };
        let account_id: i64 =
            sqlx::query_scalar("SELECT account_id FROM collections WHERE id = $1")
                .bind(collection_id)
                .fetch_one(pool)
                .await?;
        collections.push((collection_id, account_id));
    }

    let comment = report_comment(activity);
    let uri = report_uri(activity, &account.uri);

    let mut reported = Vec::new();
    let targets = account::find_many(pool, &target_account_ids).await?;
    for (target_account_id, target) in target_account_ids.into_iter().zip(targets) {
        let status_ids: Vec<i64> = statuses
            .iter()
            .filter(|(_, account_id, _)| *account_id == target_account_id)
            .map(|(id, _, _)| *id)
            .collect();
        let collection_ids: Vec<i64> = collections
            .iter()
            .filter(|(_, account_id)| *account_id == target_account_id)
            .map(|(id, _)| *id)
            .collect();

        let replied_to_local = if status_ids.is_empty() {
            false
        } else {
            let reply_targets: Vec<i64> = statuses
                .iter()
                .filter(|(_, account_id, _)| *account_id == target_account_id)
                .filter_map(|(_, _, in_reply_to)| *in_reply_to)
                .collect();
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM accounts \
                 WHERE id = ANY($1) AND domain IS NULL)",
            )
            .bind(&reply_targets)
            .fetch_one(pool)
            .await?
        };

        let decision = target.decision(false);
        let permanently_deleted = decision.is_deleted()
            && !crate::app::lib::inline_renderer::has_deletion_request(pool, target.id).await?;
        if decision.is_suspended()
            || permanently_deleted
            || (!target.is_local() && !replied_to_local)
        {
            continue;
        }

        let report = report_service::call(
            pool,
            redis,
            ap_ctx,
            &account,
            &target,
            &Options {
                status_ids,
                collection_ids,
                comment: comment.clone(),
                uri: uri.clone(),
                ..Options::default()
            },
        )
        .await?;
        reported.push(report.id);
    }

    Ok(Outcome::Reported(reported))
}

fn object_uris(activity: &Activity) -> Vec<String> {
    let object = activity.object();

    let values = match object {
        Value::Array(items) => items
            .iter()
            .map(crate::app::helpers::json_ld_helper::value_or_id)
            .collect::<Vec<_>>(),
        other => vec![crate::app::helpers::json_ld_helper::value_or_id(other)],
    };

    values
        .into_iter()
        .filter_map(|value| match value {
            Some(Value::String(uri)) => Some(uri),
            _ => None,
        })
        .collect()
}

fn report_comment(activity: &Activity) -> String {
    activity
        .json()
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .chars()
        .take(COMMENT_SIZE_LIMIT)
        .collect()
}

fn report_uri(activity: &Activity, account_uri: &str) -> Option<String> {
    let id = activity.json().get("id").and_then(Value::as_str)?;
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(account_uri, Some(id))
        .unwrap_or(true)
    {
        return None;
    }
    Some(id.to_owned())
}
