use std::collections::HashSet;

use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_replies_service::{self, Filter, Options};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::status::StatusRow;
use crate::models::worker_batch::WorkerBatch;

pub const MAX_REPLIES: usize = 1_000;

pub const MAX_PAGES: usize = 500;

pub async fn perform(
    context: &mut Context<'_>,
    root_status_id: i64,
    options: &Options,
    jid: &str,
    signer: Option<Signer<'_>>,
) -> AppResult<Vec<String>> {
    let outcome = run(context, root_status_id, options, signer).await;

    if let Some(batch_id) = options.batch_id.as_deref() {
        let batch = WorkerBatch::new(Some(batch_id));
        let mut redis = context.redis.clone();
        batch.remove_job(&mut redis, jid, false).await?;
    }

    outcome
}

async fn run(
    context: &mut Context<'_>,
    root_status_id: i64,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<Vec<String>> {
    let Some(root) = StatusRow::find_by_id(context.pool, root_status_id).await? else {
        return Ok(Vec::new());
    };
    if root.decision().is_local() {
        return Ok(Vec::new());
    }
    if !root.should_fetch_replies(context.pool, context.now).await? {
        return Ok(Vec::new());
    }
    let Some(root_uri) = root.uri.clone() else {
        return Ok(Vec::new());
    };

    let draft = match signer {
        None => context.signer_for(None).await?,
        Some(_) => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signer.or(signing.as_ref());

    sqlx::query("UPDATE statuses SET fetched_replies_at = $2, updated_at = $2 WHERE id = $1")
        .bind(root.id)
        .bind(context.now.naive_utc())
        .execute(context.pool)
        .await?;

    let root_body = fetch(context, &root_uri, signer)
        .await
        .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    let Some(root_body) = root_body else {
        return Ok(Vec::new());
    };

    workers::perform_async(
        context.redis,
        workers::fetch_reply(),
        vec![
            Value::String(root_uri.clone()),
            prefetched_arguments(options, &root_body),
        ],
    )
    .await?;

    let Some((mut queue, mut pages)) =
        replies_of(context, &root_uri, &root_body, MAX_PAGES, options, signer).await?
    else {
        return Ok(Vec::new());
    };

    let mut fetched: HashSet<String> = queue.iter().cloned().collect();

    while !queue.is_empty() && fetched.len() < MAX_REPLIES && pages < MAX_PAGES {
        let Some(next) = queue.pop() else { break };

        let Some(body) = fetch(context, &next, signer).await.ok().flatten() else {
            continue;
        };
        let Some((found, new_pages)) =
            replies_of(context, &next, &body, MAX_PAGES - pages, options, signer).await?
        else {
            continue;
        };

        for uri in found {
            if fetched.insert(uri.clone()) {
                queue.push(uri);
            }
        }
        pages += new_pages;
    }

    Ok(fetched.into_iter().collect())
}

async fn fetch(
    context: &Context<'_>,
    uri: &str,
    signer: Option<Signer<'_>>,
) -> Result<Option<Value>, crate::app::helpers::json_ld_helper::FetchError> {
    crate::app::helpers::json_ld_helper::fetch_resource(
        uri,
        false,
        crate::app::helpers::json_ld_helper::RaiseOnError::None,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await
}

async fn replies_of(
    context: &mut Context<'_>,
    uri: &str,
    body: &Value,
    max_pages: usize,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<Option<(Vec<String>, usize)>> {
    let Some(replies) = body.get("replies") else {
        return Ok(None);
    };

    activitypub_fetch_replies_service::call_with(
        context,
        uri,
        replies,
        &Options {
            max_pages: Some(max_pages),
            ..options.clone()
        },
        Filter::All,
        signer,
    )
    .await
}

fn prefetched_arguments(options: &Options, body: &Value) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(request_id) = options.request_id.as_deref() {
        map.insert(
            "request_id".to_owned(),
            Value::String(request_id.to_owned()),
        );
    }
    map.insert("prefetched_body".to_owned(), body.clone());
    Value::Object(map)
}
