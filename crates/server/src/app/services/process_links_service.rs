use std::collections::HashSet;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::resolve_url_service;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::tagged_object::TaggedObject;
use crate::vendor::addressable_uri::Uri;

pub struct Draft<'a> {
    pub id: Option<i64>,
    pub local: bool,
    pub text: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaggedCollection {
    pub collection_id: i64,
    pub uri: Option<String>,
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &Draft<'_>,
    signer: Option<Signer<'_>>,
) -> AppResult<Vec<TaggedCollection>> {
    if !status.local {
        return Ok(Vec::new());
    }

    let previous = match status.id {
        Some(id) => TaggedObject::for_status(context.pool, id).await?,
        None => Vec::new(),
    };
    let urls = scan_urls(status.text)?;

    let hosts: Vec<String> = urls
        .iter()
        .filter_map(|url| url.host().map(str::to_owned))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let valid_domains: HashSet<String> = if hosts.is_empty() {
        HashSet::new()
    } else {
        sqlx::query_scalar::<_, String>(
            "SELECT domain FROM instances \
             WHERE domain = ANY($1) AND domain NOT IN (SELECT domain FROM domain_blocks)",
        )
        .bind(&hosts)
        .fetch_all(context.pool)
        .await?
        .into_iter()
        .collect()
    };

    let mut current: Vec<i64> = Vec::new();

    for url in &urls {
        let text = url.to_s();

        let mut collection_id = crate::app::lib::activitypub_tag_manager::uri_to_resource(
            context.pool,
            Some(&text),
            crate::app::lib::activitypub_tag_manager::ResourceKind::Collection,
            context.tag_manager,
            context.ostatus,
        )
        .await?
        .map(|resolved| resolved.id);

        if collection_id.is_none() && url.host().is_some_and(|host| valid_domains.contains(host)) {
            collection_id =
                match resolve_url_service::call(verifier, context, storage, &text, None, signer)
                    .await?
                {
                    Some(resolve_url_service::Resolved::Collection(id)) => Some(id),
                    _ => None,
                };
        }

        let Some(collection_id) = collection_id else {
            continue;
        };
        if current.contains(&collection_id) {
            continue;
        }

        current.push(collection_id);
    }

    let mut tagged = Vec::with_capacity(current.len());
    for collection_id in &current {
        let existing = previous
            .iter()
            .find(|object| object.object_id == Some(*collection_id));

        let uri = match existing {
            Some(object) => object.uri.clone(),
            None => {
                let collection =
                    crate::models::collection::Collection::find(context.pool, *collection_id)
                        .await?;
                context.uris.uri_for(
                    &crate::app::lib::activitypub_tag_manager::Target::FeaturedCollection {
                        id: collection.id,
                        account_id: collection.account_id,
                        local: collection.local,
                        uri: collection.uri.clone(),
                        url: collection.url.clone(),
                    },
                )
            }
        };

        if existing.is_none() {
            if let Some(status_id) = status.id {
                TaggedObject::upsert_collection(
                    context.pool,
                    status_id,
                    *collection_id,
                    uri.as_deref(),
                )
                .await?;
            }
        }

        tagged.push(TaggedCollection {
            collection_id: *collection_id,
            uri,
        });
    }

    if status.id.is_none() {
        return Ok(tagged);
    }

    let removed: Vec<i64> = previous
        .iter()
        .filter(|object| object.object_id.is_none_or(|id| !current.contains(&id)))
        .map(|object| object.id)
        .collect();

    if !removed.is_empty() {
        TaggedObject::delete_by_ids(context.pool, &removed).await?;
    }

    Ok(tagged)
}

fn scan_urls(text: &str) -> AppResult<Vec<Uri>> {
    let mut out = Vec::new();
    for entity in crate::app::lib::extractor::extract_urls(text) {
        out.push(Uri::parse_str(&entity.url)?.normalize()?);
    }
    Ok(out)
}
