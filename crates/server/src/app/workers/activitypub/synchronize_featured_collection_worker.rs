use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_featured_collection_service::{self, Options};
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;
use crate::vendor::ruby_json::truthy;

pub fn options_from(options: Option<&serde_json::Value>) -> Options {
    let mut merged = Options {
        collection: None,
        note: true,
        hashtag: false,
        request_id: None,
    };
    let Some(map) = options.and_then(serde_json::Value::as_object) else {
        return merged;
    };
    if let Some(collection) = map.get("collection") {
        merged.collection = Some(collection.clone());
    }
    if let Some(note) = map.get("note") {
        merged.note = truthy(note);
    }
    if let Some(hashtag) = map.get("hashtag") {
        merged.hashtag = truthy(hashtag);
    }
    if let Some(request_id) = map.get("request_id").and_then(serde_json::Value::as_str) {
        merged.request_id = Some(request_id.to_owned());
    }
    merged
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account_id: i64,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let account = match account::find(context.pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    activitypub_fetch_featured_collection_service::call(
        verifier, context, storage, &account, options, signer,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_fetch_notes_and_not_hashtags() {
        let options = options_from(None);
        assert!(options.note);
        assert!(!options.hashtag);
        assert!(options.collection.is_none());
    }

    #[test]
    fn the_argument_hash_is_deep_merged_over_the_defaults() {
        let raw = serde_json::json!({ "hashtag": true, "request_id": "abc" });
        let options = options_from(Some(&raw));
        assert!(options.note);
        assert!(options.hashtag);
        assert_eq!(options.request_id.as_deref(), Some("abc"));
    }
}
