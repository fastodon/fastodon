use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use serde_json::Value;
use sqlx::postgres::PgPoolOptions;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
pub use crate::app::services::post_status_service::PollOptions;
use crate::app::services::{
    process_hashtags_service, process_links_service, process_mentions_service,
};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::poll::{NewPoll, PollChanges, PollRow};
use crate::models::status::{StatusRow, MEDIA_ATTACHMENTS_LIMIT};

pub const POLL_NOTIFY_DELAY: i64 = 5 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadedFile {
    pub original_filename: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaAttributes {
    pub id: String,
    pub thumbnail: Option<UploadedFile>,
    pub description: Option<Option<String>>,
    pub focus: Option<Option<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub media_ids: Option<Vec<String>>,
    pub media_attributes: Option<Vec<MediaAttributes>>,
    pub poll: Option<Option<PollOptions>>,
    pub text: Option<String>,
    pub spoiler_text: Option<String>,
    pub sensitive: Option<bool>,
    pub language: Option<String>,
    pub quote_approval_policy: Option<i32>,
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &StatusRow,
    account_id: i64,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<StatusRow> {
    let account = crate::models::account::find(context.pool, status.account_id).await?;
    let transaction_pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(context.pool.options().get_acquire_timeout())
        .connect_with((*context.pool.connect_options()).clone())
        .await?;
    sqlx::query("BEGIN").execute(&transaction_pool).await?;
    let transaction_result = {
        let mut transaction_context = Context {
            pool: &transaction_pool,
            redis: &mut *context.redis,
            tag_manager: context.tag_manager,
            ostatus: context.ostatus,
            routes: context.routes,
            uris: context.uris,
            ap_ctx: context.ap_ctx,
            config: context.config,
            environment: context.environment,
            loader: context.loader,
            s3_permissions: context.s3_permissions,
            cache_buster_enabled: context.cache_buster_enabled,
            ffprobe_binary: context.ffprobe_binary,
            binaries: context.binaries,
            date: context.date,
            now: context.now,
        };
        apply_transaction(
            &mut transaction_context,
            storage,
            status,
            &account,
            account_id,
            options,
        )
        .await
    };
    let (mut working, previous_expires_at, text_changed) = match transaction_result {
        Ok(Some(result)) => {
            sqlx::query("COMMIT").execute(&transaction_pool).await?;
            result
        }
        Ok(None) => {
            sqlx::query("ROLLBACK").execute(&transaction_pool).await?;
            return StatusRow::find(context.pool, status.id).await;
        }
        Err(error) => {
            let _ = sqlx::query("ROLLBACK").execute(&transaction_pool).await;
            return Err(error);
        }
    };

    queue_poll_notifications(context, &working, previous_expires_at).await?;

    if text_changed {
        reset_preview_card(context, &working).await?;
    }

    update_metadata(verifier, context, storage, &mut working, &account, signer).await?;
    broadcast_updates(context, &working).await?;

    crate::models::concerns::status::search_concern::queue_indexes(
        context.redis,
        working.proper_id(),
    )
    .await?;

    StatusRow::find(context.pool, status.id).await
}

async fn apply_transaction(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &StatusRow,
    account: &AccountRow,
    account_id: i64,
    options: &Options,
) -> AppResult<Option<(StatusRow, Option<chrono::NaiveDateTime>, bool)>> {
    let mut working = status.clone();
    let mut media_attachments_changed = false;
    let mut poll_changed = false;
    let previous_expires_at = match working.poll_id {
        Some(poll_id) => PollRow::find_optional(context.pool, poll_id)
            .await?
            .and_then(|poll| poll.expires_at),
        None => None,
    };

    create_previous_edit(context, &working, account).await?;
    if options.media_ids.is_some() {
        media_attachments_changed =
            update_media_attachments(context, storage, &mut working, account, options).await?;
    }
    if let Some(poll) = &options.poll {
        poll_changed = update_poll(
            context,
            &mut working,
            account,
            poll.as_ref(),
            previous_expires_at,
        )
        .await?;
    }
    let Some(text_changed) = update_immediate_attributes(
        context,
        &mut working,
        account,
        options,
        poll_changed,
        media_attachments_changed,
    )
    .await?
    else {
        return Ok(None);
    };
    create_edit(context, &working, account, account_id).await?;
    Ok(Some((working, previous_expires_at, text_changed)))
}

async fn update_media_attachments(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    account: &AccountRow,
    options: &Options,
) -> AppResult<bool> {
    let previous = MediaAttachmentRow::for_status(context.pool, status.id).await?;
    let previous_ordered = ordered_ids(status, &previous);
    let mut next = validate_media(context, status, account, options).await?;
    let mut changed = false;

    for attributes in options.media_attributes.as_deref().unwrap_or_default() {
        let wanted = crate::vendor::ruby_coerce::to_i(&attributes.id);
        let Some(index) = next.iter().position(|media| media.id == wanted) else {
            continue;
        };

        if let Some(thumbnail) = &attributes.thumbnail {
            let mut media = next[index].clone();
            media
                .attach_thumbnail(
                    context.pool,
                    storage,
                    &thumbnail.bytes,
                    &thumbnail.original_filename,
                    context.binaries,
                )
                .await?;
            next[index] = media;
            changed = true;
        }

        let media = &next[index];
        let description = attributes.description.clone();
        let description_changed = description
            .as_ref()
            .is_some_and(|description| description != &media.description);

        let mut file_meta = media.file_meta.clone().unwrap_or(Value::Null);
        let file_meta_changed = match &attributes.focus {
            None => false,
            Some(focus) => {
                let parsed = focus.as_deref().and_then(parse_focus);
                let object = match file_meta.as_object_mut() {
                    Some(object) => object,
                    None => {
                        file_meta = Value::Object(serde_json::Map::new());
                        file_meta.as_object_mut().expect("just built an object")
                    }
                };
                let next_focus = parsed.map(|(x, y)| serde_json::json!({ "x": x, "y": y }));
                let previous_focus = object.get("focus").cloned();
                match next_focus {
                    Some(value) => {
                        object.insert("focus".to_owned(), value.clone());
                        previous_focus != Some(value)
                    }
                    None => object.remove("focus").is_some(),
                }
            }
        };

        if description_changed || file_meta_changed {
            let description = description.unwrap_or_else(|| media.description.clone());
            sqlx::query(
                "UPDATE media_attachments SET description = $2, file_meta = $3, \
                 updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
            )
            .bind(media.id)
            .bind(&description)
            .bind(&file_meta)
            .execute(context.pool)
            .await?;
            changed = true;
        }
    }

    let added: Vec<i64> = next
        .iter()
        .filter(|media| !previous.iter().any(|old| old.id == media.id))
        .map(|media| media.id)
        .collect();
    if !added.is_empty() {
        sqlx::query("UPDATE media_attachments SET status_id = $2 WHERE id = ANY($1)")
            .bind(&added)
            .bind(status.id)
            .execute(context.pool)
            .await?;
    }

    let mut ordered = Vec::new();
    for id in options
        .media_ids
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|id| crate::vendor::ruby_coerce::to_i(id))
    {
        if next.iter().any(|media| media.id == id) && !ordered.contains(&id) {
            ordered.push(id);
        }
    }

    if previous_ordered != ordered {
        changed = true;
    }
    status.ordered_media_attachment_ids = Some(ordered);

    Ok(changed)
}

fn ordered_ids(status: &StatusRow, attachments: &[MediaAttachmentRow]) -> Vec<i64> {
    match &status.ordered_media_attachment_ids {
        Some(ids) if !ids.is_empty() => ids.clone(),
        _ => attachments.iter().map(|media| media.id).collect(),
    }
}

fn parse_focus(value: &str) -> Option<(f64, f64)> {
    let (x, y) = value.split_once(',')?;
    Some((
        crate::vendor::ruby_coerce::to_f(x),
        crate::vendor::ruby_coerce::to_f(y),
    ))
}

async fn validate_media(
    context: &Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    options: &Options,
) -> AppResult<Vec<MediaAttachmentRow>> {
    let Some(media_ids) = options.media_ids.as_deref().filter(|ids| !ids.is_empty()) else {
        return Ok(Vec::new());
    };

    if media_ids.len() > MEDIA_ATTACHMENTS_LIMIT {
        return Err(AppError::RawValidation(
            crate::app::lib::validation_error_formatter::t(
                "media_attachments.validations.too_many",
                &[],
            ),
        ));
    }

    let requested: Vec<i64> = media_ids
        .iter()
        .map(|id| crate::vendor::ruby_coerce::to_i(id))
        .collect();
    let taken: Vec<i64> = requested
        .iter()
        .copied()
        .take(MEDIA_ATTACHMENTS_LIMIT)
        .collect();

    let media = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM media_attachments \
         WHERE account_id = $1 AND (status_id IS NULL OR status_id = $2) \
           AND scheduled_status_id IS NULL AND id = ANY($3) ORDER BY id ASC",
        crate::models::media_attachment::COLUMNS
    )))
    .bind(account.id)
    .bind(status.id)
    .bind(&taken)
    .fetch_all(context.pool)
    .await?;

    let not_found: Vec<String> = requested
        .iter()
        .filter(|id| !media.iter().any(|attachment| attachment.id == **id))
        .map(|id| id.to_string())
        .collect();
    if !not_found.is_empty() {
        return Err(AppError::RawValidation(
            crate::app::lib::validation_error_formatter::t(
                "media_attachments.validations.not_found",
                &[("ids", not_found.join(", "))],
            ),
        ));
    }

    if media.len() > 1
        && media
            .iter()
            .any(|attachment| matches!(attachment.kind_name(), Some("audio" | "video")))
    {
        return Err(AppError::RawValidation(
            crate::app::lib::validation_error_formatter::t(
                "media_attachments.validations.images_and_video",
                &[],
            ),
        ));
    }

    if media.iter().any(MediaAttachmentRow::is_not_processed) {
        return Err(AppError::RawValidation(
            crate::app::lib::validation_error_formatter::t(
                "media_attachments.validations.not_ready",
                &[],
            ),
        ));
    }

    Ok(media)
}

async fn update_poll(
    context: &mut Context<'_>,
    status: &mut StatusRow,
    account: &AccountRow,
    poll: Option<&PollOptions>,
    previous_expires_at: Option<chrono::NaiveDateTime>,
) -> AppResult<bool> {
    let previous = match status.poll_id {
        Some(poll_id) => PollRow::find_optional(context.pool, poll_id).await?,
        None => None,
    };
    let mut changed = false;

    match poll {
        Some(poll) => {
            let expires_at = poll
                .expires_in
                .map(|seconds| (context.now + chrono::Duration::seconds(seconds)).naive_utc());

            let saved = match previous {
                Some(existing) => {
                    if existing.options != poll.options || existing.multiple != poll.multiple {
                        changed = true;
                    }
                    let updated = existing
                        .update(
                            context.pool,
                            context.redis,
                            PollChanges {
                                options: Some(poll.options.clone()),
                                hide_totals: Some(poll.hide_totals),
                                multiple: Some(poll.multiple),
                                expires_at: Some(expires_at),
                                ..PollChanges::default()
                            },
                        )
                        .await?;
                    if changed {
                        sqlx::query("DELETE FROM poll_votes WHERE poll_id=$1")
                            .bind(updated.id)
                            .execute(context.pool)
                            .await?;
                        let tallies = vec![0_i64; updated.options.len()];
                        let reset = sqlx::query_as::<_, PollRow>(sqlx::AssertSqlSafe(format!(
                            "UPDATE polls SET cached_tallies=$2,votes_count=0,voters_count=0,\
                             lock_version=lock_version+1,updated_at=now() WHERE id=$1 RETURNING {}",
                            crate::models::poll::COLUMNS
                        )))
                        .bind(updated.id)
                        .bind(tallies)
                        .fetch_one(context.pool)
                        .await?;
                        reset.reset_parent_cache(context.redis).await?;
                        reset
                    } else {
                        updated
                    }
                }
                None => {
                    changed = true;
                    PollRow::create(
                        context.pool,
                        NewPoll {
                            account_id: account.id,
                            status_id: status.id,
                            options: poll.options.clone(),
                            cached_tallies: Vec::new(),
                            expires_at,
                            hide_totals: poll.hide_totals,
                            multiple: poll.multiple,
                            voters_count: Some(0),
                            votes_count: 0,
                        },
                    )
                    .await?
                }
            };

            status.poll_id = Some(saved.id);
            sqlx::query("UPDATE statuses SET poll_id = $2 WHERE id = $1")
                .bind(status.id)
                .bind(saved.id)
                .execute(context.pool)
                .await?;

            if previous_expires_at != saved.expires_at {
                changed = true;
            }
        }
        None => {
            if let Some(existing) = previous {
                sqlx::query(
                    "DELETE FROM notifications WHERE activity_type='Poll' AND activity_id=$1",
                )
                .bind(existing.id)
                .execute(context.pool)
                .await?;
                sqlx::query("DELETE FROM poll_votes WHERE poll_id=$1")
                    .bind(existing.id)
                    .execute(context.pool)
                    .await?;
                sqlx::query("DELETE FROM polls WHERE id=$1")
                    .bind(existing.id)
                    .execute(context.pool)
                    .await?;
                existing.reset_parent_cache(context.redis).await?;
                changed = true;
                status.poll_id = None;
                sqlx::query("UPDATE statuses SET poll_id = NULL WHERE id = $1")
                    .bind(status.id)
                    .execute(context.pool)
                    .await?;
            }
            if previous_expires_at.is_some() {
                changed = true;
            }
        }
    }

    Ok(changed)
}

async fn update_immediate_attributes(
    context: &mut Context<'_>,
    status: &mut StatusRow,
    account: &AccountRow,
    options: &Options,
    poll_changed: bool,
    media_attachments_changed: bool,
) -> AppResult<Option<bool>> {
    let original = status.clone();
    let has_quote: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM quotes WHERE status_id = $1)")
            .bind(status.id)
            .fetch_one(context.pool)
            .await?;
    let spoiler_consumed = !has_quote && options.text.as_deref().is_some_and(is_blank);

    if let Some(text) = &options.text {
        status.text = if spoiler_consumed {
            options.spoiler_text.clone().unwrap_or_default()
        } else {
            text.clone()
        };
    }

    if options.spoiler_text.is_some() && !spoiler_consumed {
        status.spoiler_text = options.spoiler_text.clone().unwrap_or_default();
    }

    if options.sensitive.is_some() || (options.spoiler_text.is_some() && !spoiler_consumed) {
        status.sensitive = options.sensitive.unwrap_or(false)
            || options
                .spoiler_text
                .as_deref()
                .is_some_and(|text| !is_blank(text));
    }

    let settings =
        crate::app::services::post_status_service::user_settings(context, account.id).await?;
    status.language = crate::app::helpers::languages_helper::valid_locale_cascade([
        options.language.as_deref(),
        status.language.as_deref(),
        settings
            .as_ref()
            .and_then(|settings| settings.preferred_posting_language())
            .as_deref(),
        Some(crate::config::i18n::default_locale(
            crate::config::env::process(),
        )),
    ]);

    if let Some(policy) = options.quote_approval_policy {
        status.quote_approval_policy = policy;
    }

    crate::models::status::validate_contents(
        context.pool,
        &crate::models::status::Contents {
            local: status.is_local(),
            reblog: status.reblog_of_id.is_some(),
            with_media: status
                .ordered_media_attachment_ids
                .as_ref()
                .is_some_and(|ids| !ids.is_empty()),
            with_quote: has_quote,
            spoiler_text: &status.spoiler_text,
            text: &status.text,
        },
    )
    .await?;

    let attributes_changed = status.text != original.text
        || status.spoiler_text != original.spoiler_text
        || status.sensitive != original.sensitive
        || status.language != original.language
        || status.quote_approval_policy != original.quote_approval_policy
        || status.ordered_media_attachment_ids != original.ordered_media_attachment_ids
        || status.poll_id != original.poll_id;

    if !(attributes_changed || poll_changed || media_attachments_changed) {
        return Ok(None);
    }

    status.edited_at = Some(context.now.naive_utc());

    sqlx::query(
        "UPDATE statuses SET text = $2, spoiler_text = $3, sensitive = $4, language = $5, \
         quote_approval_policy = $6, ordered_media_attachment_ids = $7, poll_id = $8, \
         edited_at = $9, updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(status.id)
    .bind(&status.text)
    .bind(&status.spoiler_text)
    .bind(status.sensitive)
    .bind(&status.language)
    .bind(status.quote_approval_policy)
    .bind(&status.ordered_media_attachment_ids)
    .bind(status.poll_id)
    .bind(status.edited_at)
    .execute(context.pool)
    .await?;

    Ok(Some(status.text != original.text))
}

async fn reset_preview_card(context: &mut Context<'_>, status: &StatusRow) -> AppResult<()> {
    sqlx::query("DELETE FROM preview_cards_statuses WHERE status_id = $1")
        .bind(status.id)
        .execute(context.pool)
        .await?;
    workers::perform_async(
        context.redis,
        workers::link_crawl(),
        vec![serde_json::json!(status.id)],
    )
    .await?;
    Ok(())
}

async fn update_metadata<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    account: &AccountRow,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    process_hashtags_service::call(context.pool, context.redis, status, &[]).await?;

    let mut text = status.text.clone();
    process_mentions_service::call(
        context,
        storage,
        &mut process_mentions_service::Draft {
            id: Some(status.id),
            account_id: status.account_id,
            local: account.is_local(),
            text: &mut text,
        },
    )
    .await?;
    status.text = text;

    process_links_service::call(
        verifier,
        context,
        storage,
        &process_links_service::Draft {
            id: Some(status.id),
            local: account.is_local(),
            text: &status.text,
        },
        signer,
    )
    .await?;

    Ok(())
}

async fn broadcast_updates(context: &mut Context<'_>, status: &StatusRow) -> AppResult<()> {
    workers::perform_async(
        context.redis,
        workers::distribution(),
        vec![
            serde_json::json!(status.id),
            serde_json::json!({ "update": true }),
        ],
    )
    .await?;
    workers::perform_async(
        context.redis,
        workers::activitypub_status_update_distribution(),
        vec![serde_json::json!(status.id)],
    )
    .await?;
    Ok(())
}

async fn queue_poll_notifications(
    context: &mut Context<'_>,
    status: &StatusRow,
    previous_expires_at: Option<chrono::NaiveDateTime>,
) -> AppResult<()> {
    let Some(poll_id) = status.poll_id else {
        return Ok(());
    };
    let Some(poll) = PollRow::find_optional(context.pool, poll_id).await? else {
        return Ok(());
    };
    let Some(expires_at) = poll.expires_at else {
        return Ok(());
    };

    if previous_expires_at.is_some_and(|previous| previous > expires_at) {
        let mut queue_redis = crate::config::redis::sidekiq_connection(context.redis).await?;
        crate::app::jobs::remove_scheduled(
            &mut queue_redis,
            workers::poll_expiration_notify().queue(),
            "PollExpirationNotifyWorker",
            |payload| {
                payload
                    .as_array()
                    .and_then(|args| args.first())
                    .and_then(Value::as_i64)
                    == Some(poll.id)
            },
        )
        .await?;
    }

    workers::perform_in(
        context.redis,
        workers::poll_expiration_notify(),
        (expires_at.and_utc().timestamp() + POLL_NOTIFY_DELAY) as f64,
        vec![serde_json::json!(poll.id)],
    )
    .await?;

    Ok(())
}

async fn create_previous_edit(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
) -> AppResult<()> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM status_edits WHERE status_id = $1)")
            .bind(status.id)
            .fetch_one(context.pool)
            .await?;
    if exists {
        return Ok(());
    }

    snapshot(
        context,
        status,
        account,
        Some(status.created_at),
        None,
        false,
    )
    .await
}

async fn create_edit(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    account_id: i64,
) -> AppResult<()> {
    snapshot(context, status, account, None, Some(account_id), true).await
}

async fn snapshot(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    at_time: Option<chrono::NaiveDateTime>,
    account_id: Option<i64>,
    rate_limit: bool,
) -> AppResult<()> {
    let attachments = MediaAttachmentRow::for_status(context.pool, status.id).await?;
    let all_ids: Vec<i64> = attachments.iter().map(|row| row.id).collect();
    let descriptions: HashMap<i64, Option<String>> = attachments
        .iter()
        .map(|row| (row.id, row.description.clone()))
        .collect();
    let poll_options = match status.poll_id {
        Some(poll_id) => PollRow::find_optional(context.pool, poll_id)
            .await?
            .map(|poll| poll.options),
        None => None,
    };
    let quote_id = crate::models::quote::Quote::find_by_status(context.pool, status.id)
        .await?
        .map(|quote| quote.id);

    crate::models::status_edit::snapshot(
        context.pool,
        context.redis,
        status,
        &crate::models::status_edit::Snapshot {
            all_media_attachment_ids: &all_ids,
            descriptions: &descriptions,
            poll_options: poll_options.as_deref(),
            account_id,
            at_time,
            quote_id,
            rate_limit,
        },
        account.is_local(),
        context.now.timestamp(),
    )
    .await?;
    Ok(())
}
