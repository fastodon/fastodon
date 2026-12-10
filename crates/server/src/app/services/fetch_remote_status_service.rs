use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_status_service as activitypub_service;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::fetch_resource_service;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    url: &str,
    prefetched_body: Option<&str>,
    request_id: Option<&str>,
    signer: Option<Signer<'_>>,
) -> AppResult<Option<activitypub_service::Outcome>> {
    let (resource_url, prefetched_body) = match prefetched_body {
        Some(body) => (url.to_owned(), body.to_owned()),
        None => {
            let outcome = fetch_resource_service::call(
                url,
                context.date,
                context.environment,
                signer,
                crate::app::lib::request::DEFAULT_BODY_LIMIT,
            )
            .await;
            match outcome.resource {
                Some(resource) => (resource.url, resource.prefetched_body),
                None => return Ok(None),
            }
        }
    };

    let options = activitypub_service::Options {
        prefetched_body: Some(prefetched_body),
        request_id: request_id.map(str::to_owned),
        ..activitypub_service::Options::default()
    };

    Ok(Some(
        activitypub_service::call(verifier, context, storage, &resource_url, &options).await?,
    ))
}
