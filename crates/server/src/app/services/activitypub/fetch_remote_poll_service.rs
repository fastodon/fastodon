use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::activitypub_process_status_update_service as process_status_update_service;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::poll::PollRow;
use crate::models::status::StatusRow;

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    poll: &PollRow,
    signer: Option<Signer<'_>>,
) -> AppResult<Option<process_status_update_service::Outcome>> {
    let mut status = StatusRow::find(context.pool, poll.status_id).await?;
    let Some(uri) = status.uri.clone() else {
        return Ok(None);
    };

    let draft = match signer {
        None => context.signer_for(None).await?,
        Some(_) => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signer.or(signing.as_ref());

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

    let Some(json) = json else {
        return Ok(None);
    };

    if !crate::app::helpers::json_ld_helper::supported_context(
        Some(&json),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) {
        return Ok(None);
    }

    Ok(Some(
        process_status_update_service::call(
            verifier,
            context,
            storage,
            &mut status,
            &json,
            &json,
            None,
            None,
        )
        .await?,
    ))
}
