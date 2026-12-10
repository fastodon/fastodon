use crate::app::lib::activitypub_activity::ActivityOptions;
use crate::app::services::activitypub_process_activity_service::{
    self as process_activity_service, ActorVerifier,
};
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    MissingActor,
    InvalidRecord,
    Processed(process_activity_service::Outcome),
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut process_activity_service::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    actor_id: i64,
    body: &str,
    delivered_to_account_id: Option<i64>,
    actor_type: &str,
) -> AppResult<Outcome> {
    if actor_type != "Account" {
        return Ok(Outcome::MissingActor);
    }
    let Some(actor) = crate::models::account::find_by_id(context.pool, actor_id).await? else {
        return Ok(Outcome::MissingActor);
    };
    let options = ActivityOptions {
        delivered_to_account_id,
        delivery: true,
        override_timestamps: true,
        ..ActivityOptions::default()
    };
    match process_activity_service::call(verifier, context, storage, body, actor, options).await {
        Ok(outcome) => Ok(Outcome::Processed(outcome)),
        Err(
            AppError::Validation(_) | AppError::DetailedValidation(_) | AppError::RecordInvalid(_),
        ) => Ok(Outcome::InvalidRecord),
        Err(error) => Err(error),
    }
}
