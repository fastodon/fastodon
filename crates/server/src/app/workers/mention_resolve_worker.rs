use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_account_service as fetch_remote_account_service;
use crate::app::services::activitypub_fetch_remote_actor_service::Options;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::StatusRow;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status_id: i64,
    uri: &str,
    request_id: Option<&str>,
) -> AppResult<()> {
    if StatusRow::find_by_id(context.pool, status_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    let mut account_id = crate::app::lib::activitypub_tag_manager::uri_to_actor(
        context.pool,
        Some(uri),
        context.tag_manager,
        context.ostatus,
    )
    .await?
    .map(|resolved| resolved.id);

    if account_id.is_none() {
        account_id = fetch_remote_account_service::call(
            context,
            storage,
            uri,
            &Options {
                request_id: request_id.map(str::to_owned),
                suppress_errors: true,
                ..Options::default()
            },
        )
        .await?
        .ok()
        .flatten()
        .map(|account| account.id);
    }

    let Some(account_id) = account_id else {
        return Ok(());
    };

    sqlx::query(
        "INSERT INTO mentions (status_id, account_id, silent, created_at, updated_at) \
         VALUES ($1, $2, FALSE, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (account_id, status_id) \
         DO UPDATE SET silent = EXCLUDED.silent, updated_at = EXCLUDED.updated_at",
    )
    .bind(status_id)
    .bind(account_id)
    .execute(context.pool)
    .await?;

    Ok(())
}
