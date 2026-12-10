use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::blank;

use crate::app::services::activitypub_fetch_remote_actor_service as actor_service;
use crate::app::services::activitypub_process_account_service::Context;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::keypair::{self, Keypair, LegacyKeypair};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
    #[error("{0}")]
    Fetch(#[from] crate::app::helpers::json_ld_helper::FetchError),
}

fn error(message: impl Into<String>) -> Error {
    Error::Message(message.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Stored(Box<Keypair>),
    Legacy(Box<LegacyKeypair>),
    None,
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    uri: &str,
    suppress_errors: bool,
) -> AppResult<Result<Found, Error>> {
    match resolve(context, storage, uri, suppress_errors).await? {
        Ok(found) => Ok(Ok(found)),
        Err(failure @ Error::Fetch(_)) => Ok(Err(failure)),
        Err(failure) => {
            tracing::debug!("Fetching key {uri} failed: {failure}");
            if suppress_errors {
                Ok(Ok(Found::None))
            } else {
                Ok(Err(failure))
            }
        }
    }
}

async fn resolve(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    uri: &str,
    suppress_errors: bool,
) -> AppResult<Result<Found, Error>> {
    if is_blank(uri) {
        return Ok(Err(error("No key URI given")));
    }

    let draft = context.signer_for(None).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();

    let json = match crate::app::helpers::json_ld_helper::fetch_resource(
        uri,
        true,
        crate::app::helpers::json_ld_helper::RaiseOnError::None,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await
    {
        Ok(json) => json,
        Err(failure) => return Ok(Err(Error::Fetch(failure))),
    };

    let Some(json) = json else {
        return Ok(Err(error(format!("Unable to fetch key JSON at {uri}"))));
    };

    let actor_type = is_actor_type(&json);
    let multikey = is_multikey(&json);
    let supported = if multikey {
        let context = json.get("@context").unwrap_or(&Value::Null);
        [
            "https://www.w3.org/ns/cid/v1",
            "http://www.w3.org/ns/cid/v1",
        ]
        .iter()
        .any(|uri| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                context,
                &Value::String((*uri).to_owned()),
            )
        })
    } else {
        crate::app::helpers::json_ld_helper::supported_context(
            Some(&json),
            crate::app::lib::activitypub_tag_manager::CONTEXT,
        ) || (crate::app::helpers::json_ld_helper::supported_security_context(Some(&json))
            && !json.get("owner").is_none_or(blank)
            && !actor_type)
    };
    if !supported {
        return Ok(Err(error(format!(
            "Unsupported JSON-LD context for document {uri}"
        ))));
    }

    if !(actor_type || is_public_key(&json)) {
        return Ok(Err(error(format!("Unexpected object type for key {uri}"))));
    }

    if actor_type {
        let actor_uri = json.get("id").and_then(Value::as_str).unwrap_or_default();
        return Ok(Ok(keypair_from_actor_json(
            context,
            storage,
            actor_uri,
            &json,
            uri,
            suppress_errors,
        )
        .await?));
    }

    let owner_field = if multikey { "controller" } else { "owner" };
    let owner_uri = match crate::app::helpers::json_ld_helper::value_or_id(
        json.get(owner_field).unwrap_or(&Value::Null),
    ) {
        Some(Value::String(owner)) => owner,
        _ => String::new(),
    };

    let owner = match crate::app::helpers::json_ld_helper::fetch_resource(
        &owner_uri,
        false,
        crate::app::helpers::json_ld_helper::RaiseOnError::None,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await
    {
        Ok(owner) => owner,
        Err(failure) => return Ok(Err(Error::Fetch(failure))),
    };

    let Some(owner) = owner else {
        return Ok(Err(error(format!(
            "Unable to fetch actor JSON {owner_uri}"
        ))));
    };

    if !crate::app::helpers::json_ld_helper::supported_context(
        Some(&owner),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) {
        return Ok(Err(error(format!(
            "Unsupported JSON-LD context for document {owner_uri}"
        ))));
    }

    if !is_actor_type(&owner) {
        return Ok(Err(error(format!(
            "Unexpected object type for actor {owner_uri} (expected any of: {:?})",
            actor_service::SUPPORTED_TYPES
        ))));
    }

    let confirmation_field = if multikey {
        "assertionMethod"
    } else {
        "publicKey"
    };
    let confirmed = crate::app::helpers::json_ld_helper::as_array(
        owner.get(confirmation_field).unwrap_or(&Value::Null),
    )
    .iter()
    .filter_map(
        |value| match crate::app::helpers::json_ld_helper::value_or_id(value) {
            Some(Value::String(id)) => Some(id),
            _ => None,
        },
    )
    .any(|id| Some(id.as_str()) == json.get("id").and_then(Value::as_str));
    if !confirmed {
        return Ok(Err(error(format!(
            "publicKey id for {owner_uri} does not correspond to {}",
            json.get("id").and_then(Value::as_str).unwrap_or_default()
        ))));
    }

    let found =
        keypair_from_actor_json(context, storage, &owner_uri, &owner, uri, suppress_errors).await?;
    if !matches!(found, Found::None) || !multikey {
        return Ok(Ok(found));
    }
    let Some((key_type, public_key)) = json
        .get("publicKeyMultibase")
        .and_then(Value::as_str)
        .and_then(keypair::decode_multikey)
    else {
        return Ok(Ok(Found::None));
    };
    let Some(actor_id) = crate::app::lib::activitypub_tag_manager::uri_to_actor_id(
        context.pool,
        Some(&owner_uri),
        context.tag_manager,
    )
    .await?
    else {
        return Ok(Ok(Found::None));
    };
    let stored = keypair::upsert_remote(context.pool, actor_id, uri, &public_key, key_type).await?;
    Ok(Ok(Found::Stored(Box::new(stored))))
}

async fn keypair_from_actor_json(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    actor_uri: &str,
    actor_json: &Value,
    key_uri: &str,
    suppress_errors: bool,
) -> AppResult<Found> {
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(actor_uri, Some(key_uri))
        .unwrap_or(true)
    {
        return Ok(Found::None);
    }

    let Some(actor) = find_actor(context, storage, actor_uri, actor_json, suppress_errors).await?
    else {
        return Ok(Found::None);
    };

    if let Some(keypair) = keypair::find_by_uri(context.pool, key_uri).await? {
        if keypair.account_id == actor.id {
            return Ok(Found::Stored(Box::new(keypair)));
        }
    }

    if is_blank(&actor.public_key) {
        return Ok(Found::None);
    }

    let fallback = keypair::account_key_uri(context.uris, &actor);
    Ok(Found::Legacy(Box::new(keypair::from_legacy_account(
        &actor,
        Some(key_uri),
        &fallback,
    ))))
}

async fn find_actor(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    uri: &str,
    prefetched_body: &Value,
    suppress_errors: bool,
) -> AppResult<Option<crate::models::account::AccountRow>> {
    let existing = crate::app::lib::activitypub_tag_manager::uri_to_actor_id(
        context.pool,
        Some(uri),
        context.tag_manager,
    )
    .await?;

    if let Some(id) = existing {
        let account = crate::models::account::find(context.pool, id).await?;
        if !account
            .decision(false)
            .is_possibly_stale(context.now.timestamp())
        {
            return Ok(Some(account));
        }
    }

    let fetched = Box::pin(actor_service::call(
        context,
        storage,
        uri,
        &actor_service::Options {
            prefetched_body: Some(prefetched_body.to_string()),
            suppress_errors,
            ..Default::default()
        },
    ))
    .await?;

    match fetched {
        Ok(account) => Ok(account),
        Err(failure) => Err(crate::error::AppError::Internal(failure.to_string())),
    }
}

fn is_actor_type(json: &Value) -> bool {
    json.get("type").is_some_and(|declared| {
        actor_service::SUPPORTED_TYPES.iter().any(|wanted| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                declared,
                &Value::String((*wanted).to_owned()),
            )
        })
    })
}

fn is_public_key(json: &Value) -> bool {
    if is_multikey(json) {
        !json.get("publicKeyMultibase").is_none_or(blank)
            && !json.get("controller").is_none_or(blank)
    } else {
        !json.get("publicKeyPem").is_none_or(blank) && !json.get("owner").is_none_or(blank)
    }
}

fn is_multikey(json: &Value) -> bool {
    json.get("type").and_then(Value::as_str) == Some("Multikey")
}
