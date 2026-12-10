//! `ActivityPub::FetchRelayService`: resolves the handle an admin entered for a new relay to the
//! relay's actor, which must be an `Application` or `Service`.

use crate::app::services::activitypub_process_account_service::Context;
use crate::app::services::resolve_account_service;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;

pub const SUPPORTED_TYPES: [&str; 2] = ["Application", "Service"];

/// The relay actor, or the message upstream raises as `FetchRelayService::Error` (shown on the
/// handle field).
pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    acct: &str,
) -> AppResult<Result<AccountRow, String>> {
    let resolved = resolve_account_service::call(
        context,
        storage,
        acct,
        &resolve_account_service::Options {
            suppress_errors: true,
            ..Default::default()
        },
    )
    .await?;
    let Ok(Some(account)) = resolved else {
        return Ok(Err("Could not resolve relay actor from handle".to_owned()));
    };

    let supported = account
        .actor_type
        .as_deref()
        .is_some_and(|actor_type| SUPPORTED_TYPES.contains(&actor_type));
    if !supported {
        return Ok(Err(format!(
            "Unsupported actor type, must be one of: {}",
            SUPPORTED_TYPES.join(", ")
        )));
    }

    Ok(Ok(account))
}
