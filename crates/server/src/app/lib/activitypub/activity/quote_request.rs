use serde_json::Value;

use super::Activity;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::quote::Quote;
use crate::models::status::StatusRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    MismatchedHost,
    NotQuotable,
    Accepted(i64),
    Rejected,
    Noop,
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
) -> AppResult<Outcome> {
    let account = crate::models::account::find(context.pool, activity.account().id).await?;
    let activity_id = activity.json().get("id").and_then(Value::as_str);

    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, activity_id)
        .unwrap_or(true)
    {
        return Ok(Outcome::MismatchedHost);
    }

    let object_uri = activity.object_uri();
    let Some(quoted_status_id) = activity
        .status_from_uri(
            context.pool,
            object_uri.as_deref(),
            context.tag_manager,
            context.ostatus,
        )
        .await?
    else {
        return Ok(Outcome::NotQuotable);
    };
    let quoted_status = StatusRow::find(context.pool, quoted_status_id).await?;
    let quoted_author =
        crate::models::account::find(context.pool, quoted_status.account_id).await?;

    if !quoted_author.is_local()
        || !quoted_status.is_distributable()
        || quoted_status.reblog_of_id.is_some()
    {
        return Ok(Outcome::NotQuotable);
    }

    let facts = crate::policies::status_policy::StatusPolicyFacts::load(
        context.pool,
        quoted_status.id,
        Some(account.id),
    )
    .await?;
    let quote_policy = quoted_status
        .decision()
        .quote_policy_for_account_db(context.pool, Some(account.id))
        .await?;

    if facts.quote(quote_policy) {
        accept(
            verifier,
            context,
            storage,
            activity,
            &account,
            &quoted_status,
            &quoted_author,
        )
        .await
    } else {
        reject(context, activity, &account, &quoted_status, &quoted_author).await
    }
}

async fn accept<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    quoted_status: &StatusRow,
    quoted_author: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let instrument_uri = instrument_uri(activity);

    let mut status_id = activity
        .status_from_uri(
            context.pool,
            instrument_uri.as_deref(),
            context.tag_manager,
            context.ostatus,
        )
        .await?;

    if status_id.is_none() {
        status_id =
            import_instrument(verifier, context, storage, activity, account, quoted_author).await?;
    }

    if status_id.is_none() {
        if let Some(uri) = instrument_uri.as_deref() {
            Box::pin(
                crate::app::services::activitypub_fetch_remote_status_service::call(
                    verifier,
                    context,
                    storage,
                    uri,
                    &crate::app::services::activitypub_fetch_remote_status_service::Options {
                        on_behalf_of: Some(quoted_author.id),
                        request_id: activity.options().request_id.clone(),
                        ..Default::default()
                    },
                ),
            )
            .await?;
            status_id = activity
                .status_from_uri(
                    context.pool,
                    Some(uri),
                    context.tag_manager,
                    context.ostatus,
                )
                .await?;
        }
    }

    let Some(status_id) = status_id else {
        return Ok(Outcome::Noop);
    };
    let status = StatusRow::find(context.pool, status_id).await?;
    let Some(mut quote) = Quote::find_by_status(context.pool, status.id).await? else {
        return Ok(Outcome::Noop);
    };

    if quote.quoted_status_id != Some(quoted_status.id) || status.account_id != account.id {
        return Ok(Outcome::Noop);
    }

    quote.ensure_quoted_access(context.pool).await?;

    let activity_uri = activity
        .json()
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    sqlx::query(
        "UPDATE quotes SET activity_uri = $2, updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(quote.id)
    .bind(&activity_uri)
    .execute(context.pool)
    .await?;
    quote.activity_uri = activity_uri;

    quote.accept(context.pool, context.redis, None).await?;

    let payload = quote_payload(
        context,
        &quote,
        &status,
        account,
        quoted_status,
        quoted_author,
        true,
    )
    .await?;
    workers::perform_async(
        context.redis,
        workers::activitypub_delivery(),
        vec![
            serde_json::json!(payload),
            serde_json::json!(quoted_status.account_id),
            serde_json::json!(account.inbox_url),
        ],
    )
    .await?;

    workers::perform_async(
        context.redis,
        workers::local_notification(),
        vec![
            serde_json::json!(quoted_status.account_id),
            serde_json::json!(quote.id),
            serde_json::json!("Quote"),
            serde_json::json!("quote"),
        ],
    )
    .await?;

    workers::perform_async(
        context.redis,
        workers::distribution(),
        vec![
            serde_json::json!(status.id),
            serde_json::json!({ "update": true, "skip_notifications": true }),
        ],
    )
    .await?;

    Ok(Outcome::Accepted(quote.id))
}

async fn import_instrument<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    quoted_author: &crate::models::account::AccountRow,
) -> AppResult<Option<i64>> {
    let Some(Value::Object(instrument)) = activity.json().get("instrument") else {
        return Ok(None);
    };

    let mut instrument = instrument.clone();
    if let Some(context_value) = activity.json().get("@context") {
        instrument.insert("@context".to_owned(), context_value.clone());
    }
    let id = instrument
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned);

    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, id.as_deref())
        .unwrap_or(true)
    {
        return Ok(None);
    }
    let Some(id) = id else {
        return Ok(None);
    };

    Box::pin(
        crate::app::services::activitypub_fetch_remote_status_service::call(
            verifier,
            context,
            storage,
            &id,
            &crate::app::services::activitypub_fetch_remote_status_service::Options {
                prefetched_body: Some(Value::Object(instrument).to_string()),
                on_behalf_of: Some(quoted_author.id),
                request_id: activity.options().request_id.clone(),
                ..Default::default()
            },
        ),
    )
    .await?;

    activity
        .status_from_uri(
            context.pool,
            Some(&id),
            context.tag_manager,
            context.ostatus,
        )
        .await
}

async fn reject(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    quoted_status: &StatusRow,
    quoted_author: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let record = crate::app::serializers::ap_serializer::QuoteRecord {
        id: 0,
        activity_uri: activity
            .json()
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        account: crate::app::lib::inline_renderer::account_ref(account),
        quoted_account: Some(crate::app::lib::inline_renderer::account_ref(quoted_author)),
        quoted_account_id: Some(quoted_author.id),
        quoted_status: Some(crate::app::lib::inline_renderer::status_ref(
            quoted_status,
            quoted_author,
            None,
        )),
        status: pending_status_ref(account, instrument_uri(activity)),
        allow_post_inlining: false,
        status_note: None,
        approval_uri: None,
        approved: false,
    };

    let payload = crate::vendor::active_support_json::encode(
        &crate::app::serializers::ap_serializer::render(
            &crate::app::serializers::ap_serializer::reject_quote_request(context.ap_ctx, &record),
        ),
    );
    workers::perform_async(
        context.redis,
        workers::activitypub_delivery(),
        vec![
            serde_json::json!(payload),
            serde_json::json!(quoted_status.account_id),
            serde_json::json!(account.inbox_url),
        ],
    )
    .await?;

    Ok(Outcome::Rejected)
}

async fn quote_payload(
    context: &Context<'_>,
    quote: &Quote,
    status: &StatusRow,
    account: &crate::models::account::AccountRow,
    quoted_status: &StatusRow,
    quoted_author: &crate::models::account::AccountRow,
    approved: bool,
) -> AppResult<String> {
    let record = crate::app::serializers::ap_serializer::QuoteRecord {
        id: quote.id,
        activity_uri: quote.activity_uri.clone(),
        account: crate::app::lib::inline_renderer::account_ref(account),
        quoted_account: Some(crate::app::lib::inline_renderer::account_ref(quoted_author)),
        quoted_account_id: Some(quoted_author.id),
        quoted_status: Some(crate::app::lib::inline_renderer::status_ref(
            quoted_status,
            quoted_author,
            None,
        )),
        status: crate::app::lib::inline_renderer::status_ref(status, account, None),
        allow_post_inlining: false,
        status_note: None,
        approval_uri: quote.approval_uri.clone(),
        approved,
    };

    Ok(crate::vendor::active_support_json::encode(
        &crate::app::serializers::ap_serializer::render(
            &crate::app::serializers::ap_serializer::accept_quote_request(context.ap_ctx, &record),
        ),
    ))
}

fn pending_status_ref(
    account: &crate::models::account::AccountRow,
    uri: Option<String>,
) -> crate::app::lib::activitypub_tag_manager::StatusRef {
    crate::app::lib::activitypub_tag_manager::StatusRef {
        id: 0,
        account: crate::app::lib::inline_renderer::account_ref(account),
        local: false,
        reblog: false,
        object_type: crate::app::lib::activitypub_tag_manager::ObjectType::Note,
        uri,
        url: None,
        conversation: None,
    }
}

fn instrument_uri(activity: &Activity) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(
        activity.json().get("instrument").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}
