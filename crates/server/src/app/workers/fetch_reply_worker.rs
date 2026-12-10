use crate::app::lib::activitypub_activity::{announce, create};
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_status_service::Outcome;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::activitypub_process_activity_service::ItemOutcome;
use crate::app::services::fetch_remote_status_service;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::worker_batch::WorkerBatch;

#[derive(Debug, Clone, Copy)]
pub struct BatchJob<'a> {
    pub batch_id: &'a str,
    pub jid: &'a str,
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    child_url: &str,
    prefetched_body: Option<&str>,
    request_id: Option<&str>,
    batch: Option<BatchJob<'_>>,
) -> AppResult<()> {
    let outcome = fetch_remote_status_service::call(
        verifier,
        context,
        storage,
        child_url,
        prefetched_body,
        request_id,
        None,
    )
    .await;

    let created = matches!(
        &outcome,
        Ok(Some(Outcome::Performed(item)))
            if matches!(
                item.as_ref(),
                ItemOutcome::Create(create::Outcome::Created(_))
                    | ItemOutcome::Announce(announce::Outcome::Created(_))
            )
    );

    if let Some(BatchJob { batch_id, jid }) = batch {
        let batch = WorkerBatch::new(Some(batch_id));
        let mut redis = context.redis.clone();
        batch.remove_job(&mut redis, jid, created).await?;
    }

    outcome.map(|_| ())
}
