use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::worker_batch::WorkerBatch;

pub const MAX_REPLIES: usize = 5;

pub const MAX_ALL_REPLIES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    SameHost,
    All,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub max_pages: Option<usize>,
    pub allow_synchronous_requests: bool,
    pub batch_id: Option<String>,
    pub request_id: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_pages: None,
            allow_synchronous_requests: true,
            batch_id: None,
            request_id: None,
        }
    }
}

pub async fn call(
    context: &mut Context<'_>,
    reference_uri: &str,
    collection_or_uri: &Value,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<Option<(Vec<String>, usize)>> {
    call_with(
        context,
        reference_uri,
        collection_or_uri,
        options,
        Filter::SameHost,
        signer,
    )
    .await
}

pub async fn call_with(
    context: &mut Context<'_>,
    reference_uri: &str,
    collection_or_uri: &Value,
    options: &Options,
    filter: Filter,
    signer: Option<Signer<'_>>,
) -> AppResult<Option<(Vec<String>, usize)>> {
    if !options.allow_synchronous_requests && !collection_or_uri.is_object() {
        return Ok(None);
    }

    let max_pages = if options.allow_synchronous_requests {
        options.max_pages.or(Some(1))
    } else {
        Some(1)
    };

    let max_items = match filter {
        Filter::SameHost => MAX_REPLIES,
        Filter::All => MAX_ALL_REPLIES,
    };

    let draft = match signer {
        None => context.signer_for(None).await?,
        Some(_) => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signer.or(signing.as_ref());

    let fetched = crate::app::helpers::json_ld_helper::collection_items(
        collection_or_uri,
        max_pages,
        Some(max_items),
        Some(reference_uri),
        context.date,
        context.environment,
        signer,
    )
    .await
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;

    let Some((items, pages)) = fetched else {
        return Ok(None);
    };

    let items = match filter {
        Filter::SameHost => filter_replies(reference_uri, &items),
        Filter::All => filter_all_replies(context.pool, reference_uri, &items).await?,
    };

    let batch = WorkerBatch::new(options.batch_id.as_deref());
    let batch_id = batch.id().to_owned();
    let request_id = options.request_id.clone();
    let args: Vec<Vec<Value>> = items
        .iter()
        .map(|uri| {
            vec![
                serde_json::json!(uri),
                serde_json::json!({ "request_id": request_id, "batch_id": batch_id }),
            ]
        })
        .collect();

    let redis = &mut context.redis.clone();
    batch
        .within(|_| async move { workers::perform_bulk(redis, workers::fetch_reply(), args).await })
        .await?;

    Ok(Some((items, pages)))
}

async fn filter_all_replies(
    pool: &sqlx::PgPool,
    status_uri: &str,
    items: &[Value],
) -> AppResult<Vec<String>> {
    let mut uris: Vec<String> = items
        .iter()
        .filter_map(|item| {
            crate::app::helpers::json_ld_helper::value_or_id(item)
                .as_ref()
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();

    let parent_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM statuses WHERE deleted_at IS NULL AND uri = $1 \
             ORDER BY id DESC LIMIT 1",
    )
    .bind(status_uri)
    .fetch_optional(pool)
    .await?;

    if let Some(parent_id) = parent_id {
        let unsubscribed: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT ON (statuses.id) statuses.uri FROM statuses \
             JOIN accounts ON accounts.id = statuses.account_id \
             LEFT JOIN follows ON follows.target_account_id = accounts.id \
             LEFT JOIN accounts AS followers_accounts \
                    ON followers_accounts.id = follows.account_id \
             WHERE statuses.deleted_at IS NULL AND statuses.local = FALSE \
               AND statuses.uri IS NOT NULL AND NOT (statuses.uri = ANY($1)) \
               AND statuses.in_reply_to_id = $2 \
               AND (followers_accounts.domain IS NOT NULL \
                    OR NOT (follows.created_at < statuses.updated_at) \
                    OR follows.id IS NULL) \
             ORDER BY statuses.id DESC",
        )
        .bind(&uris)
        .bind(parent_id)
        .fetch_all(pool)
        .await?;
        uris.extend(unsubscribed);
    }

    let now = chrono::Utc::now();
    let initial = (now - chrono::Duration::minutes(
        crate::models::concerns::status::fetch_replies_concern::FETCH_REPLIES_INITIAL_WAIT_MINUTES,
    ))
    .naive_utc();
    let cooldown = (now
        - chrono::Duration::minutes(
            crate::models::concerns::status::fetch_replies_concern::FETCH_REPLIES_COOLDOWN_MINUTES,
        ))
    .naive_utc();

    let dont_update: Vec<String> = sqlx::query_scalar(
        "SELECT uri FROM statuses WHERE deleted_at IS NULL AND uri = ANY($1) \
         AND ((local = TRUE OR uri IS NULL) OR created_at >= $2 OR fetched_replies_at >= $3)",
    )
    .bind(&uris)
    .bind(initial)
    .bind(cooldown)
    .fetch_all(pool)
    .await?;

    sqlx::query(
        "UPDATE statuses SET fetched_replies_at = (now() AT TIME ZONE 'UTC'), \
           updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE deleted_at IS NULL AND uri = ANY($1) AND local = FALSE AND uri IS NOT NULL \
           AND created_at <= $2 AND (fetched_replies_at IS NULL OR fetched_replies_at <= $3)",
    )
    .bind(&uris)
    .bind(initial)
    .bind(cooldown)
    .execute(pool)
    .await?;

    Ok(uris
        .into_iter()
        .filter(|uri| !dont_update.contains(uri))
        .take(MAX_ALL_REPLIES)
        .collect())
}

fn filter_replies(reference_uri: &str, items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| {
            crate::app::helpers::json_ld_helper::value_or_id(item)
                .as_ref()
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|uri| {
            crate::app::helpers::json_ld_helper::non_matching_uri_hosts(reference_uri, Some(uri))
                != Some(true)
        })
        .take(MAX_REPLIES)
        .collect()
}
