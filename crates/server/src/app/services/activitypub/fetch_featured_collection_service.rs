use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_status_service as fetch_remote_status_service;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::concerns::attachmentable::Storage;
use crate::models::featured_tag::FeaturedTag;
use crate::models::status_pin::StatusPin;

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub collection: Option<Value>,
    pub note: bool,
    pub hashtag: bool,
    pub request_id: Option<String>,
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let featured_collection_url = account
        .featured_collection_url
        .clone()
        .filter(|url| !crate::vendor::ruby_string::is_blank(url));

    let target = match &options.collection {
        Some(collection) if !crate::app::helpers::json_ld_helper::blank(collection) => {
            collection.clone()
        }
        _ => match &featured_collection_url {
            Some(url) => Value::String(url.clone()),
            None => return Ok(()),
        },
    };

    if account.decision(false).is_suspended() || account.is_local() {
        return Ok(());
    }

    let representative_draft = match signer {
        None => context.signer_for(None).await?,
        Some(_) => None,
    };
    let representative_signing = representative_draft
        .map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let representative_signer = signer.or(representative_signing.as_ref());

    let json = crate::app::helpers::json_ld_helper::fetch_collection_page(
        &target,
        Some(&account.uri),
        context.date,
        context.environment,
        representative_signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await?;

    let Some(json) = json.filter(|json| !crate::app::helpers::json_ld_helper::blank(json)) else {
        return Ok(());
    };

    let follower_id = account::first_local_unsuspended_follower(context.pool, account.id).await?;
    let follower_draft = match signer {
        None => context.signer_for(follower_id).await?,
        Some(_) => None,
    };
    let follower_signing = follower_draft
        .map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let follower_signer = signer.or(follower_signing.as_ref());

    let fetched = crate::app::helpers::json_ld_helper::collection_items(
        &json,
        Some(1),
        None,
        Some(&account.uri),
        context.date,
        context.environment,
        follower_signer,
    )
    .await?;

    let Some((items, _)) = fetched else {
        return Ok(());
    };

    if options.note {
        process_note_items(verifier, context, storage, account, &items, options).await?;
    }
    if options.hashtag {
        process_hashtag_items(context, account, &items).await?;
    }

    Ok(())
}

async fn process_note_items<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    items: &[Value],
    options: &Options,
) -> AppResult<()> {
    let on_behalf_of = account::first_local_unsuspended_follower(context.pool, account.id).await?;
    let mut status_ids: Vec<i64> = Vec::new();

    for item in items {
        let is_note = item.is_string() || item.get("type").and_then(Value::as_str) == Some("Note");
        if !is_note {
            continue;
        }

        let Some(uri) = crate::app::helpers::json_ld_helper::value_or_id(item)
            .as_ref()
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            continue;
        };

        if crate::app::lib::activitypub_tag_manager::local_uri(Some(&uri), context.tag_manager)
            || crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, Some(&uri))
                .unwrap_or(true)
        {
            continue;
        }

        let outcome = fetch_remote_status_service::call(
            verifier,
            context,
            storage,
            &uri,
            &fetch_remote_status_service::Options {
                on_behalf_of,
                expected_actor_uri: Some(account.uri.clone()),
                request_id: options.request_id.clone(),
                ..fetch_remote_status_service::Options::default()
            },
        )
        .await?;

        let Some(status_id) = outcome.status_id() else {
            continue;
        };
        let owner: Option<i64> =
            sqlx::query_scalar("SELECT account_id FROM statuses WHERE id = $1")
                .bind(status_id)
                .fetch_optional(context.pool)
                .await?;
        if owner != Some(account.id) {
            continue;
        }

        status_ids.push(status_id);
    }

    let pinned: Vec<i64> =
        sqlx::query_scalar("SELECT status_id FROM status_pins WHERE account_id = $1")
            .bind(account.id)
            .fetch_all(context.pool)
            .await?;

    let mut to_add = status_ids.clone();
    let mut to_remove = Vec::new();
    for status_id in pinned {
        if status_ids.contains(&status_id) {
            to_add.retain(|candidate| *candidate != status_id);
        } else {
            to_remove.push(status_id);
        }
    }

    if !to_remove.is_empty() {
        sqlx::query("DELETE FROM status_pins WHERE account_id = $1 AND status_id = ANY($2)")
            .bind(account.id)
            .bind(&to_remove)
            .execute(context.pool)
            .await?;
    }

    for status_id in to_add {
        StatusPin::create(context.pool, account.id, status_id).await?;
    }

    Ok(())
}

async fn process_hashtag_items(
    context: &mut Context<'_>,
    account: &AccountRow,
    items: &[Value],
) -> AppResult<()> {
    let names: Vec<String> =
        crate::app::services::activitypub_fetch_featured_tags_collection_service::hashtag_names(
            items,
        )
        .iter()
        .map(|name| crate::app::lib::hashtag_normalizer::normalize(name))
        .collect();

    let existing: Vec<String> = sqlx::query_scalar(
        "SELECT tags.name FROM featured_tags \
         INNER JOIN tags ON tags.id = featured_tags.tag_id \
         WHERE featured_tags.account_id = $1",
    )
    .bind(account.id)
    .fetch_all(context.pool)
    .await?;

    let mut to_add = names.clone();
    let mut to_remove = Vec::new();
    for name in existing {
        if names.contains(&name) {
            to_add.retain(|candidate| *candidate != name);
        } else {
            to_remove.push(name);
        }
    }

    if !to_remove.is_empty() {
        sqlx::query(
            "DELETE FROM featured_tags WHERE account_id = $1 AND tag_id IN \
             (SELECT id FROM tags WHERE name = ANY($2))",
        )
        .bind(account.id)
        .bind(&to_remove)
        .execute(context.pool)
        .await?;
    }

    for name in to_add {
        FeaturedTag::create_indexed(context.pool, context.redis, account.id, &name).await?;
    }

    Ok(())
}
