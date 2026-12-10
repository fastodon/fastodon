use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::update_status_service;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account;
use crate::models::account_warning::{AccountWarning, Action};
use crate::models::appeal::Appeal;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::StatusRow;

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    appeal: &mut Appeal,
    strike: &AccountWarning,
    current_account_id: i64,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let target_account_id = strike.target_account_id.ok_or_else(|| {
        crate::app::lib::validation_error_formatter::validation(&[
            crate::app::lib::validation_error_formatter::Entry::new(
                crate::models::account_warning::MODEL_NAME,
                "target_account",
                "required",
            ),
        ])
    })?;

    undo_strike_action(
        verifier,
        context,
        storage,
        strike,
        target_account_id,
        signer,
    )
    .await?;
    mark_strike_as_appealed(context, appeal, strike, current_account_id).await?;
    queue_workers(context, strike, target_account_id).await?;
    notify_target_account(context, appeal, target_account_id).await
}

async fn undo_strike_action<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    strike: &AccountWarning,
    target_account_id: i64,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    match Action::from_i32(strike.action) {
        Some(Action::Disable) => undo_disable(context, target_account_id).await,
        Some(Action::DeleteStatuses) => Ok(()),
        Some(Action::MarkStatusesAsSensitive) => {
            undo_mark_statuses_as_sensitive(verifier, context, storage, strike, signer).await
        }
        Some(Action::Sensitive) => {
            let mut account = account::find(context.pool, target_account_id).await?;
            account.unsensitize(context.pool, context.redis).await
        }
        Some(Action::Silence) => {
            let mut account = account::find(context.pool, target_account_id).await?;
            account.unsilence(context.pool, context.redis).await
        }
        Some(Action::Suspend) => {
            let mut account = account::find(context.pool, target_account_id).await?;
            account.unsuspend(context.pool, context.redis).await
        }
        _ => Ok(()),
    }
}

async fn undo_disable(context: &mut Context<'_>, target_account_id: i64) -> AppResult<()> {
    let user_id: Option<i64> =
        crate::models::user::id_for_account(context.pool, target_account_id).await?;

    let Some(user_id) = user_id else {
        return Ok(());
    };

    let mut user = crate::models::user::PersistedUser::find(context.pool, user_id).await?;
    user.enable(context.pool, context.redis, chrono::Utc::now())
        .await
}

async fn undo_mark_statuses_as_sensitive<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    strike: &AccountWarning,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let representative = account::representative(context.pool).await?;
    let status_ids = strike.status_ids_present(context.pool).await?;

    for status in StatusRow::find_many(context.pool, &status_ids).await? {
        if status.deleted_at.is_some() {
            continue;
        }

        let has_media: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM media_attachments WHERE status_id = $1)",
        )
        .bind(status.id)
        .fetch_one(context.pool)
        .await?;
        if !has_media {
            continue;
        }

        update_status_service::call(
            verifier,
            context,
            storage,
            &status,
            representative.id,
            &update_status_service::Options {
                sensitive: Some(false),
                ..update_status_service::Options::default()
            },
            signer,
        )
        .await?;
    }

    Ok(())
}

async fn mark_strike_as_appealed(
    context: &mut Context<'_>,
    appeal: &mut Appeal,
    strike: &AccountWarning,
    current_account_id: i64,
) -> AppResult<()> {
    appeal.approve(context.pool, current_account_id).await?;

    sqlx::query(
        "UPDATE account_warnings SET overruled_at = (now() AT TIME ZONE 'UTC'), \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(strike.id)
    .execute(context.pool)
    .await?;

    Ok(())
}

async fn queue_workers(
    context: &mut Context<'_>,
    strike: &AccountWarning,
    target_account_id: i64,
) -> AppResult<()> {
    if Action::from_i32(strike.action) != Some(Action::Suspend) {
        return Ok(());
    }

    workers::perform_async(
        context.redis,
        workers::admin_unsuspension(),
        vec![serde_json::json!(target_account_id)],
    )
    .await?;

    Ok(())
}

async fn notify_target_account(
    context: &mut Context<'_>,
    appeal: &Appeal,
    target_account_id: i64,
) -> AppResult<()> {
    let user_id: Option<i64> =
        crate::models::user::id_for_account(context.pool, target_account_id).await?;

    let Some(user_id) = user_id else {
        return Ok(());
    };

    workers::user_mail_delivery::enqueue(
        context.redis,
        user_id,
        workers::user_mail_delivery::Action::AppealApproved {
            appeal_id: appeal.id,
        },
        &crate::models::user::mailer_locale(),
        None,
    )
    .await?;

    Ok(())
}
