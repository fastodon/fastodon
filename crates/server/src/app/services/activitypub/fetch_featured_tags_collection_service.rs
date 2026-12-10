use crate::vendor::ruby_string::is_blank;
use std::collections::BTreeMap;

use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::featured_tag::{FeaturedTag, LIMIT};

pub async fn call(
    context: &mut Context<'_>,
    account: &AccountRow,
    url: &str,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    if is_blank(url) || account.decision(false).is_suspended() || account.is_local() {
        return Ok(());
    }

    let follower_id = account::first_local_unsuspended_follower(context.pool, account.id).await?;
    let draft = match signer {
        None => context.signer_for(follower_id).await?,
        Some(_) => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signer.or(signing.as_ref());

    let json = crate::app::helpers::json_ld_helper::fetch_resource(
        url,
        false,
        crate::app::helpers::json_ld_helper::RaiseOnError::None,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await?;

    let Some(json) = json else {
        return Ok(());
    };

    if !crate::app::helpers::json_ld_helper::supported_context(
        Some(&json),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) {
        return Ok(());
    }

    let fetched = crate::app::helpers::json_ld_helper::collection_items(
        &json,
        Some(LIMIT as usize),
        Some(LIMIT as usize),
        Some(&account.uri),
        context.date,
        context.environment,
        signer,
    )
    .await?;

    let Some((items, _)) = fetched else {
        return Ok(());
    };

    process_items(context, account, &items).await
}

pub fn hashtag_names(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| {
            if item.get("type").and_then(Value::as_str) != Some("Hashtag") {
                return None;
            }
            item.get("name")
                .and_then(Value::as_str)
                .map(|name| name.strip_prefix('#').unwrap_or(name).to_owned())
        })
        .take(LIMIT as usize)
        .collect()
}

async fn process_items(
    context: &mut Context<'_>,
    account: &AccountRow,
    items: &[Value],
) -> AppResult<()> {
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    for name in hashtag_names(items) {
        wanted.insert(crate::app::lib::hashtag_normalizer::normalize(&name), name);
    }
    let normalized: Vec<String> = wanted.keys().cloned().collect();

    sqlx::query(
        "DELETE FROM featured_tags WHERE account_id = $1 AND tag_id IN \
         (SELECT id FROM tags WHERE NOT (name = ANY($2)))",
    )
    .bind(account.id)
    .bind(&normalized)
    .execute(context.pool)
    .await?;

    let existing: Vec<(i64, String)> = sqlx::query_as(
        "SELECT featured_tags.id, tags.name FROM featured_tags \
         INNER JOIN tags ON tags.id = featured_tags.tag_id \
         WHERE featured_tags.account_id = $1 AND tags.name = ANY($2) \
         ORDER BY featured_tags.id ASC",
    )
    .bind(account.id)
    .bind(&normalized)
    .fetch_all(context.pool)
    .await?;

    for (featured_tag_id, tag_name) in existing {
        let Some(name) = wanted.remove(&tag_name) else {
            continue;
        };
        sqlx::query(
            "UPDATE featured_tags SET name = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1",
        )
        .bind(featured_tag_id)
        .bind(&name)
        .execute(context.pool)
        .await?;
    }

    for name in wanted.into_values() {
        FeaturedTag::create_indexed(context.pool, context.redis, account.id, &name).await?;
    }

    Ok(())
}
