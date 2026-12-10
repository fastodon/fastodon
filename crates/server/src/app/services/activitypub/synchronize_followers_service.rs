use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::unfollow_service;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::follow::Follow;
use crate::models::follow_request::FollowRequest;

pub const MAX_COLLECTION_PAGES: usize = 10;

pub async fn call(
    context: &mut Context<'_>,
    account: &AccountRow,
    partial_collection_url: &str,
    expected_digest: Option<&str>,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let mut expected_followers_ids: Vec<i64> = Vec::new();
    let mut digest = expected_digest
        .filter(|value| !crate::vendor::ruby_string::is_blank(value))
        .and_then(decode_hex);

    let complete = process_collection(
        context,
        account,
        partial_collection_url,
        MAX_COLLECTION_PAGES,
        &mut expected_followers_ids,
        &mut digest,
        signer,
    )
    .await?;

    if !complete {
        return Ok(());
    }

    let digests_match = expected_digest
        .filter(|value| !crate::vendor::ruby_string::is_blank(value))
        .is_none()
        || digest.as_deref() == Some(&[0_u8; 32][..]);

    if digests_match {
        remove_unexpected_local_followers(context, account, &expected_followers_ids).await?;
    }

    Ok(())
}

pub fn decode_hex(value: &str) -> Option<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).ok())
        .collect()
}

pub fn xor_into(digest: &mut [u8], uri: &str) {
    let hashed = Sha256::digest(uri.as_bytes());
    for (slot, byte) in digest.iter_mut().zip(hashed.iter()) {
        *slot ^= byte;
    }
}

async fn process_collection(
    context: &mut Context<'_>,
    account: &AccountRow,
    collection_uri: &str,
    mut max_pages: usize,
    expected_followers_ids: &mut Vec<i64>,
    digest: &mut Option<Vec<u8>>,
    signer: Option<Signer<'_>>,
) -> AppResult<bool> {
    let draft = match signer {
        None => context.signer_for(None).await?,
        Some(_) => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signer.or(signing.as_ref());
    let (date, environment) = (context.date, context.environment);
    let fetch = |target: Value, reference: Option<String>| async move {
        crate::app::helpers::json_ld_helper::fetch_collection_page(
            &target,
            reference.as_deref(),
            date,
            environment,
            signer,
            crate::app::lib::request::DEFAULT_BODY_LIMIT,
        )
        .await
    };

    let mut collection = fetch(
        Value::String(collection_uri.to_owned()),
        Some(account.uri.clone()),
    )
    .await?;

    if !collection.as_ref().is_some_and(Value::is_object) {
        return Ok(false);
    }

    if let Some(first) = collection
        .as_ref()
        .and_then(|value| value.get("first"))
        .filter(|first| !crate::app::helpers::json_ld_helper::blank(first))
        .cloned()
    {
        collection = fetch(first, Some(account.uri.clone())).await?;
    }

    while let Some(page) = collection.clone().filter(Value::is_object) {
        let items = crate::app::helpers::json_ld_helper::as_array(
            crate::app::helpers::json_ld_helper::collection_page_items(&page)
                .unwrap_or(&Value::Null),
        );
        process_page(context, account, &items, expected_followers_ids, digest).await?;

        max_pages -= 1;

        let next = page
            .get("next")
            .filter(|next| !crate::app::helpers::json_ld_helper::blank(next))
            .cloned();
        let Some(next) = next else {
            return Ok(true);
        };
        if max_pages == 0 {
            return Ok(false);
        }

        collection = fetch(next, None).await?;
    }

    Ok(false)
}

async fn process_page(
    context: &mut Context<'_>,
    account: &AccountRow,
    items: &[Value],
    expected_followers_ids: &mut Vec<i64>,
    digest: &mut Option<Vec<u8>>,
) -> AppResult<()> {
    let uris: Vec<String> = items
        .iter()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect();
    let refs: Vec<&str> = uris.iter().map(String::as_str).collect();

    let page_expected = crate::app::lib::activitypub_tag_manager::uris_to_local_accounts(
        context.pool,
        &refs,
        context.tag_manager,
    )
    .await?;
    expected_followers_ids.extend(page_expected.iter().copied());

    if let Some(digest) = digest {
        for uri in &uris {
            xor_into(digest, uri);
        }
    }

    handle_unexpected_outgoing_follows(context, account, &page_expected).await
}

async fn handle_unexpected_outgoing_follows(
    context: &mut Context<'_>,
    account: &AccountRow,
    expected_followers: &[i64],
) -> AppResult<()> {
    for follower_id in expected_followers {
        if Follow::find_by_pair(context.pool, *follower_id, account.id)
            .await?
            .is_some()
        {
            continue;
        }

        match FollowRequest::find_by_pair(context.pool, *follower_id, account.id).await? {
            Some(request) => {
                request
                    .authorize(
                        context.pool,
                        context.redis,
                        account.is_local(),
                        Some(&context.routes.base()),
                    )
                    .await?;
            }
            None => {
                let follower = account::find(context.pool, *follower_id).await?;
                let payload = crate::app::serializers::ap_hydrate::relation_payload(
                    context.ap_ctx,
                    &follower,
                    account,
                    0,
                    None,
                    crate::app::serializers::ap_serializer::undo_follow_without_id,
                );
                workers::perform_async(
                    context.redis,
                    workers::activitypub_delivery(),
                    vec![
                        serde_json::json!(payload),
                        serde_json::json!(follower_id),
                        serde_json::json!(account.inbox_url),
                    ],
                )
                .await?;
            }
        }
    }

    Ok(())
}

async fn remove_unexpected_local_followers(
    context: &mut Context<'_>,
    account: &AccountRow,
    expected_followers_ids: &[i64],
) -> AppResult<()> {
    let unexpected: Vec<i64> = sqlx::query_scalar(
        "SELECT accounts.id FROM accounts \
         INNER JOIN follows ON accounts.id = follows.account_id \
         WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \
           AND NOT (accounts.id = ANY($2)) \
         ORDER BY accounts.id ASC",
    )
    .bind(account.id)
    .bind(expected_followers_ids)
    .fetch_all(context.pool)
    .await?;

    let mut redis = context.redis.clone();
    for follower in account::find_many(context.pool, &unexpected).await? {
        let undo_follow = |id| {
            crate::app::serializers::ap_hydrate::relation_payload(
                context.ap_ctx,
                &follower,
                account,
                id,
                None,
                crate::app::serializers::ap_serializer::undo_follow,
            )
        };
        let reject_follow = |id| {
            crate::app::serializers::ap_hydrate::relation_payload(
                context.ap_ctx,
                &follower,
                account,
                id,
                None,
                crate::app::serializers::ap_serializer::reject_follow,
            )
        };
        unfollow_service::call(
            context.pool,
            &mut redis,
            &follower,
            account,
            false,
            undo_follow,
            reject_follow,
        )
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_of_one_uri_xored_with_itself_is_zero() {
        let mut digest = Sha256::digest(b"https://example.com/users/alice").to_vec();
        xor_into(&mut digest, "https://example.com/users/alice");

        assert_eq!(digest, vec![0_u8; 32]);
    }

    #[test]
    fn hex_decoding_rejects_odd_and_non_hex_input() {
        assert_eq!(decode_hex("00ff"), Some(vec![0, 255]));
        assert_eq!(decode_hex("0"), None);
        assert_eq!(decode_hex("zz"), None);
    }
}
