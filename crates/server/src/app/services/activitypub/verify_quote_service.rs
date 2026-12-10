use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_status_service as fetch_remote_status_service;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::models::quote::Quote;
use crate::models::status::StatusRow;

pub const MAX_SYNCHRONOUS_DEPTH: i32 = 2;

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub fetchable_quoted_uri: Option<String>,
    pub prefetched_quoted_object: Option<String>,
    pub prefetched_approval: Option<String>,
    pub request_id: Option<String>,
    pub depth: Option<i32>,
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    quote: &mut Quote,
    approval_uri: Option<&str>,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let approval_uri = approval_uri
        .filter(|uri| !is_blank(uri))
        .map(str::to_owned)
        .or_else(|| quote.approval_uri.clone());

    let mut fetching_error: Option<AppError> = None;

    fetch_quoted_post_if_needed(
        verifier,
        context,
        storage,
        quote,
        options,
        &mut fetching_error,
    )
    .await?;

    if quoted_account_is_local(context, quote).await? {
        return Ok(());
    }

    if fast_track_approval(context, quote).await? {
        return Ok(());
    }

    let Some(approval_uri) = approval_uri else {
        return Ok(());
    };

    let json = fetch_approval_object(
        context,
        quote,
        &approval_uri,
        options.prefetched_approval.as_deref(),
        signer,
    )
    .await?;

    let Some(json) = json else {
        return quote.reject(context.pool).await;
    };

    let attributed_to = crate::app::helpers::json_ld_helper::value_or_id(
        json.get("attributedTo").unwrap_or(&Value::Null),
    );
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
        &approval_uri,
        attributed_to.as_ref().and_then(Value::as_str),
    )
    .unwrap_or(true)
    {
        return Ok(());
    }

    if !matching_type(&json) || !matching_quote_uri(context, quote, &json).await? {
        return Ok(());
    }

    if import_quoted_post_if_needed(
        verifier,
        context,
        storage,
        quote,
        &approval_uri,
        &json,
        options,
    )
    .await?
        && fast_track_approval(context, quote).await?
    {
        return Ok(());
    }

    if quote.quoted_status_id.is_none() {
        if let Some(error) = fetching_error {
            return Err(error);
        }
    }

    if !matching_quoted_post(context, quote, &json).await?
        || !matching_quoted_author(context, quote, &json).await?
    {
        return Ok(());
    }

    quote
        .accept(context.pool, context.redis, Some(&approval_uri))
        .await
}

async fn quoted_account_is_local(context: &Context<'_>, quote: &Quote) -> AppResult<bool> {
    let Some(quoted_account_id) = quote.quoted_account_id else {
        return Ok(false);
    };
    let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
        .bind(quoted_account_id)
        .fetch_optional(context.pool)
        .await?
        .flatten();
    Ok(domain.is_none())
}

async fn fast_track_approval(context: &mut Context<'_>, quote: &mut Quote) -> AppResult<bool> {
    if quote.quoted_status_id.is_none() {
        return Ok(false);
    }

    if Some(quote.account_id) == quote.quoted_account_id {
        quote.accept(context.pool, context.redis, None).await?;
        return Ok(true);
    }

    Ok(false)
}

async fn fetch_approval_object(
    context: &mut Context<'_>,
    quote: &Quote,
    uri: &str,
    prefetched_body: Option<&str>,
    signer: Option<Signer<'_>>,
) -> AppResult<Option<Value>> {
    if let Some(body) = prefetched_body {
        return Ok(crate::app::helpers::json_ld_helper::body_to_json(
            body,
            Some(uri),
        ));
    }

    let follower_id =
        crate::models::account::first_local_follower_id(context.pool, quote.account_id).await?;
    let draft = match signer {
        None => context.signer_for(follower_id).await?,
        Some(_) => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signer.or(signing.as_ref());

    match crate::app::helpers::json_ld_helper::fetch_resource(
        uri,
        false,
        crate::app::helpers::json_ld_helper::RaiseOnError::Temporary,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await
    {
        Ok(json) => Ok(json),
        Err(crate::app::helpers::json_ld_helper::FetchError::UnexpectedResponse(code)) => Err(
            AppError::Internal(format!("Unexpected response {code} fetching {uri}")),
        ),
        Err(crate::app::helpers::json_ld_helper::FetchError::Request(error)) => Err(error.into()),
    }
}

fn matching_type(json: &Value) -> bool {
    crate::app::helpers::json_ld_helper::supported_context(
        Some(json),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) && crate::app::helpers::json_ld_helper::equals_or_includes(
        json.get("type").unwrap_or(&Value::Null),
        &Value::String("QuoteAuthorization".to_owned()),
    )
}

async fn status_uri(context: &Context<'_>, status_id: i64) -> AppResult<Option<String>> {
    let status = StatusRow::find_by_id(context.pool, status_id).await?;
    let Some(status) = status else {
        return Ok(None);
    };
    let account = crate::models::account::find(context.pool, status.account_id).await?;
    Ok(context
        .uris
        .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
            crate::app::lib::inline_renderer::status_ref(&status, &account, None),
        )))
}

async fn matching_quote_uri(context: &Context<'_>, quote: &Quote, json: &Value) -> AppResult<bool> {
    let expected = status_uri(context, quote.status_id).await?;
    let found = crate::app::helpers::json_ld_helper::value_or_id(
        json.get("interactingObject").unwrap_or(&Value::Null),
    );
    Ok(expected.as_deref() == found.as_ref().and_then(Value::as_str))
}

async fn matching_quoted_post(
    context: &Context<'_>,
    quote: &Quote,
    json: &Value,
) -> AppResult<bool> {
    let Some(quoted_status_id) = quote.quoted_status_id else {
        return Ok(false);
    };
    let expected = status_uri(context, quoted_status_id).await?;
    let found = crate::app::helpers::json_ld_helper::value_or_id(
        json.get("interactionTarget").unwrap_or(&Value::Null),
    );
    Ok(expected.as_deref() == found.as_ref().and_then(Value::as_str))
}

async fn matching_quoted_author(
    context: &Context<'_>,
    quote: &Quote,
    json: &Value,
) -> AppResult<bool> {
    let Some(quoted_account_id) = quote.quoted_account_id else {
        return Ok(false);
    };
    let account = crate::models::account::find(context.pool, quoted_account_id).await?;
    let expected =
        context
            .uris
            .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(&account),
            ));
    let found = crate::app::helpers::json_ld_helper::value_or_id(
        json.get("attributedTo").unwrap_or(&Value::Null),
    );
    Ok(expected.as_deref() == found.as_ref().and_then(Value::as_str))
}

async fn fetch_quoted_post_if_needed<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    quote: &mut Quote,
    options: &Options,
    fetching_error: &mut Option<AppError>,
) -> AppResult<()> {
    let Some(uri) = options.fetchable_quoted_uri.as_deref() else {
        return Ok(());
    };
    let prefetched_body = options.prefetched_quoted_object.as_deref();
    let depth = options.depth.unwrap_or(0);
    if quote.quoted_status_id.is_some() {
        return Ok(());
    }

    let mut status_id = crate::app::lib::activitypub_tag_manager::uri_to_resource(
        context.pool,
        Some(uri),
        crate::app::lib::activitypub_tag_manager::ResourceKind::Status,
        context.tag_manager,
        context.ostatus,
    )
    .await?
    .map(|resolved| resolved.id);

    if status_id.is_none() && depth > MAX_SYNCHRONOUS_DEPTH {
        *fetching_error = Some(AppError::Internal("Recursion limit exceeded".to_owned()));
        return Ok(());
    }

    if status_id.is_none() {
        let on_behalf_of =
            crate::models::account::first_local_follower_id(context.pool, quote.account_id).await?;
        let outcome = fetch_remote_status_service::call(
            verifier,
            context,
            storage,
            uri,
            &fetch_remote_status_service::Options {
                prefetched_body: prefetched_body.map(str::to_owned),
                on_behalf_of,
                request_id: options.request_id.clone(),
                depth: Some(depth + 1),
                ..fetch_remote_status_service::Options::default()
            },
        )
        .await?;
        status_id = outcome.status_id();
    }

    assign_quoted_status(context, quote, status_id).await
}

async fn import_quoted_post_if_needed<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    quote: &mut Quote,
    approval_uri: &str,
    json: &Value,
    options: &Options,
) -> AppResult<bool> {
    let Some(uri) = options.fetchable_quoted_uri.as_deref() else {
        return Ok(false);
    };
    let depth = options.depth.unwrap_or(0);
    if quote.quoted_status_id.is_some() {
        return Ok(false);
    }
    let Some(target) = json.get("interactionTarget").and_then(Value::as_object) else {
        return Ok(false);
    };

    let mut object = target.clone();
    if let Some(document_context) = json.get("@context") {
        object.insert("@context".to_owned(), document_context.clone());
    }
    let object = Value::Object(object);

    if object.get("id").and_then(Value::as_str) != Some(uri)
        || crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
            approval_uri,
            object.get("id").and_then(Value::as_str),
        )
        .unwrap_or(true)
    {
        return Ok(false);
    }

    let on_behalf_of =
        crate::models::account::first_local_follower_id(context.pool, quote.account_id).await?;
    let outcome = fetch_remote_status_service::call(
        verifier,
        context,
        storage,
        uri,
        &fetch_remote_status_service::Options {
            prefetched_body: Some(object.to_string()),
            on_behalf_of,
            request_id: options.request_id.clone(),
            depth: Some(depth),
            ..fetch_remote_status_service::Options::default()
        },
    )
    .await?;

    let status_id = outcome.status_id();
    assign_quoted_status(context, quote, status_id).await?;

    Ok(quote.quoted_status_id.is_some())
}

async fn assign_quoted_status(
    context: &mut Context<'_>,
    quote: &mut Quote,
    status_id: Option<i64>,
) -> AppResult<()> {
    let Some(status_id) = status_id else {
        return Ok(());
    };
    let Some(status) = StatusRow::find_by_id(context.pool, status_id).await? else {
        return Ok(());
    };
    if status.reblog_of_id.is_some() {
        return Ok(());
    }

    let row = sqlx::query_as::<_, Quote>(sqlx::AssertSqlSafe(format!(
        "UPDATE quotes SET quoted_status_id = $2, quoted_account_id = $3, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {}",
        crate::models::quote::COLUMNS
    )))
    .bind(quote.id)
    .bind(status.id)
    .bind(status.account_id)
    .fetch_one(context.pool)
    .await?;
    *quote = row;

    Ok(())
}
