use redis::AsyncCommands;

use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_account_service as fetch_remote_account_service;
use crate::app::services::activitypub_fetch_remote_actor_service::Options;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;

pub const LAST_KNOWN_GOOD_KEY: &str = "remote_collection_repair:last_known_good";

pub async fn perform(context: &mut Context<'_>, storage: &Storage<'_>) -> AppResult<()> {
    let max_id: Option<i64> = sqlx::query_scalar("SELECT MAX(id) FROM collections")
        .fetch_one(context.pool)
        .await?;

    let mut redis = context.redis.clone();
    let last_known_good: Option<String> = redis.get(LAST_KNOWN_GOOD_KEY).await?;
    let lower_bound = last_known_good
        .as_deref()
        .and_then(|value| value.parse::<i64>().ok());

    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT collections.id FROM collections \
         JOIN accounts ON accounts.id = collections.account_id \
         WHERE collections.local = FALSE \
           AND substring(collections.uri from '/ap/users/\\d+/') \
               IS DISTINCT FROM substring(accounts.collections_url from '/ap/users/\\d+/') \
           AND ($1::bigint IS NULL OR collections.id >= $1) \
         ORDER BY collections.id ASC",
    )
    .bind(lower_bound)
    .fetch_all(context.pool)
    .await?;

    let mut successful = true;
    let draft = context.signer_for(None).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();
    for id in ids {
        let Ok(collection) = crate::models::collection::Collection::find(context.pool, id).await
        else {
            continue;
        };
        let Some(uri) = collection.uri.clone() else {
            successful = false;
            continue;
        };

        let json = crate::app::helpers::json_ld_helper::fetch_resource(
            &uri,
            false,
            crate::app::helpers::json_ld_helper::RaiseOnError::None,
            context.date,
            context.environment,
            signer,
            crate::app::lib::request::DEFAULT_BODY_LIMIT,
        )
        .await?;

        let attributed_to = json
            .as_ref()
            .and_then(|json| json.as_object())
            .and_then(|json| json.get("attributedTo"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);

        let Some(attributed_to) = attributed_to else {
            successful = false;
            continue;
        };

        let mut account_id: Option<i64> =
            sqlx::query_scalar("SELECT id FROM accounts WHERE uri = $1")
                .bind(&attributed_to)
                .fetch_optional(context.pool)
                .await?;

        if account_id.is_none() {
            account_id = fetch_remote_account_service::call(
                context,
                storage,
                &attributed_to,
                &Options::suppressing(),
            )
            .await?
            .ok()
            .flatten()
            .map(|account| account.id);
        }

        let Some(account_id) = account_id else {
            successful = false;
            continue;
        };

        sqlx::query(
            "UPDATE collections SET account_id = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1",
        )
        .bind(collection.id)
        .bind(account_id)
        .execute(context.pool)
        .await?;
    }

    if successful {
        if let Some(max_id) = max_id {
            let _: () = redis.set(LAST_KNOWN_GOOD_KEY, max_id.to_string()).await?;
        }
    }

    Ok(())
}
