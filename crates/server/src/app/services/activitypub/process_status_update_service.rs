use crate::app::helpers::json_ld_helper::present;
use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use serde_json::Value;

use crate::app::lib::activitypub::parser::status_parser::StatusParser;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::StatusRow;

pub const CRAWL_DELAY: i64 = 60;

pub const PROCESSING_DELAY_MIN: i64 = 30;

pub const PROCESSING_DELAY_MAX: i64 = 600;

pub const POLL_NOTIFY_DELAY: i64 = 5 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    UnexpectedType,
    AlreadyNewer,
    Older,
    Explicit(i64),
    Implicit(i64),
}

struct Changes {
    media: bool,
    poll: bool,
    quote: bool,
    significant: bool,
    links: Vec<String>,
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    activity_json: &Value,
    object_json: &Value,
    request_id: Option<&str>,
    forwardable_json: Option<&Value>,
) -> AppResult<Outcome> {
    let account = crate::models::account::find(context.pool, status.account_id).await?;
    let options = crate::app::lib::activitypub_activity::create::parser_options(context, &account);
    let parser = StatusParser::new(object_json, None, &options);

    if !expected_type(object_json) {
        return Ok(Outcome::UnexpectedType);
    }

    let parsed_edited_at = parser.edited_at();
    if status
        .edited_at
        .zip(parsed_edited_at)
        .is_some_and(|(current, parsed)| current > parsed)
    {
        return Ok(Outcome::AlreadyNewer);
    }

    let explicit = match (parsed_edited_at, status.edited_at) {
        (Some(parsed), None) => Some(parsed),
        (Some(parsed), Some(current)) if parsed > current => Some(parsed),
        _ => None,
    };

    if explicit.is_none()
        && status.edited_at.is_some()
        && parsed_edited_at.is_none_or(|parsed| parsed < status.edited_at.unwrap())
    {
        return Ok(Outcome::Older);
    }

    let uri = parser.uri().unwrap_or_default();
    let mut locked_redis = context.redis.clone();
    let update = Update {
        account: &account,
        parser: &parser,
        activity_json,
        object_json,
        request_id,
    };

    if let Some(edited_at) = explicit {
        let last_edit_date = status.edited_at.unwrap_or(status.created_at);
        let changes = crate::models::concerns::lockable::with_redis_lock(
            &mut locked_redis,
            &format!("create:{uri}"),
            crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
            true,
            crate::vendor::secure_random::uuid(),
            || explicit_update(verifier, context, storage, status, &update, edited_at),
        )
        .await
        .map_err(lock_error)?
        .transpose()?;

        let Some(changes) = changes else {
            return Ok(Outcome::Explicit(status.id));
        };

        if changes.significant && edited_at > last_edit_date {
            forward_activity(context, &account, status, forwardable_json).await?;
        }
        crate::models::concerns::status::search_concern::queue_indexes(
            context.redis,
            status.proper_id(),
        )
        .await?;
        return Ok(Outcome::Explicit(status.id));
    }

    let updated = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("create:{uri}"),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || implicit_update(verifier, context, storage, status, &update),
    )
    .await
    .map_err(lock_error)?
    .transpose()?;

    if updated.is_some() {
        crate::models::concerns::status::search_concern::queue_indexes(
            context.redis,
            status.proper_id(),
        )
        .await?;
    }

    Ok(Outcome::Implicit(status.id))
}

fn lock_error(error: crate::models::concerns::lockable::Error) -> AppError {
    match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    }
}

fn expected_type(json: &Value) -> bool {
    crate::app::lib::activitypub_activity::supported_object_type(json)
        || crate::app::lib::activitypub_activity::converted_object_type(json)
}

#[derive(Clone, Copy)]
struct Update<'a> {
    account: &'a AccountRow,
    parser: &'a StatusParser<'a>,
    activity_json: &'a Value,
    object_json: &'a Value,
    request_id: Option<&'a str>,
}

async fn explicit_update<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    update: &Update<'_>,
    edited_at: chrono::NaiveDateTime,
) -> AppResult<Changes> {
    let Update {
        account,
        parser,
        object_json,
        ..
    } = *update;
    let previous_edit = record_previous_edit(context, status).await?;

    let mut changes = Changes {
        media: false,
        poll: false,
        quote: false,
        significant: false,
        links: Vec::new(),
    };

    let next_media =
        update_media_attachments(context, status, account, object_json, &mut changes).await?;

    update_interaction_policies(context, status, parser).await?;
    let previous_expires_at =
        update_poll(context, status, account, object_json, true, &mut changes).await?;

    changes.significant =
        update_immediate_attributes(context, status, account, parser, &changes, edited_at).await?;

    update_metadata(context, storage, status, update, &mut changes).await?;
    crate::app::lib::activitypub_activity::create::attach_counts(context, status, parser).await?;
    create_edits(context, status, account, previous_edit, changes.significant).await?;

    verify_current_quote(verifier, context, storage, status, update).await?;

    download_media_files(context, storage, &next_media).await?;
    queue_poll_notifications(context, status, previous_expires_at).await?;

    if !changes.significant {
        return Ok(changes);
    }

    reset_preview_card(context, status, changes.links.first()).await?;
    broadcast_updates(context, status).await?;

    Ok(changes)
}

async fn implicit_update<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    update: &Update<'_>,
) -> AppResult<()> {
    let Update {
        account,
        parser,
        object_json,
        ..
    } = *update;
    let mut changes = Changes {
        media: false,
        poll: false,
        quote: false,
        significant: false,
        links: Vec::new(),
    };

    update_interaction_policies(context, status, parser).await?;
    let previous_expires_at =
        update_poll(context, status, account, object_json, false, &mut changes).await?;
    queue_poll_notifications(context, status, previous_expires_at).await?;
    update_quote_approval(context, status, parser).await?;
    verify_current_quote(verifier, context, storage, status, update).await?;
    crate::app::lib::activitypub_activity::create::attach_counts(context, status, parser).await?;
    Ok(())
}

async fn verify_current_quote<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &StatusRow,
    update: &Update<'_>,
) -> AppResult<()> {
    let Update {
        account,
        parser,
        activity_json,
        request_id,
        ..
    } = *update;
    let Some(mut quote) =
        crate::models::quote::Quote::find_by_status(context.pool, status.id).await?
    else {
        return Ok(());
    };
    let quote_uri = match parser.quote_uri() {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    };
    let approval_uri = approval_uri(context, parser);
    let quoted_object = parser.quoted_object().unwrap_or(Value::Null);
    let parent_context = activity_json.get("@context").unwrap_or(&Value::Null);
    let prefetched = crate::app::helpers::json_ld_helper::safe_prefetched_embed(
        &account.uri,
        &quoted_object,
        parent_context,
    )
    .map(|value| value.to_string());
    let result = Box::pin(
        crate::app::services::activitypub_verify_quote_service::call(
            verifier,
            context,
            storage,
            &mut quote,
            approval_uri.as_deref(),
            &crate::app::services::activitypub_verify_quote_service::Options {
                fetchable_quoted_uri: quote_uri.clone(),
                prefetched_quoted_object: prefetched,
                request_id: request_id.map(str::to_owned),
                ..Default::default()
            },
            None,
        ),
    )
    .await;
    match result {
        Ok(()) => Ok(()),
        Err(AppError::Internal(_)) if quote_uri.is_some() => {
            workers::perform_in(
                context.redis,
                workers::worker("ActivityPub::RefetchAndVerifyQuoteWorker")
                    .expect("registered quote verification worker"),
                delay() as f64,
                vec![
                    serde_json::json!(quote.id),
                    serde_json::json!(quote_uri),
                    serde_json::json!({
                        "request_id": request_id,
                        "approval_uri": approval_uri,
                    }),
                ],
            )
            .await?;
            Ok(())
        }
        Err(error) => Err(error),
    }
}

async fn update_interaction_policies(
    context: &mut Context<'_>,
    status: &mut StatusRow,
    parser: &StatusParser<'_>,
) -> AppResult<()> {
    let policy = parser.quote_policy() as i32;
    sqlx::query(
        "UPDATE statuses SET quote_approval_policy = $2, updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(status.id)
    .bind(policy)
    .execute(context.pool)
    .await?;
    status.quote_approval_policy = policy;
    Ok(())
}

async fn update_media_attachments(
    context: &mut Context<'_>,
    status: &mut StatusRow,
    account: &AccountRow,
    object_json: &Value,
    changes: &mut Changes,
) -> AppResult<Vec<(MediaAttachmentRow, bool, bool, bool)>> {
    use crate::app::lib::activitypub_media_attachment_parser as media_parser;

    let previous = MediaAttachmentRow::for_status(context.pool, status.id).await?;
    let previous_ids: Vec<i64> = status
        .ordered_media_attachment_ids
        .clone()
        .unwrap_or_else(|| previous.iter().map(|row| row.id).collect());

    let skip =
        crate::models::domain_block::rejects_media_db(context.pool, account.domain.as_deref())
            .await?;

    let mut next: Vec<(MediaAttachmentRow, bool, bool, bool)> = Vec::new();

    for attachment in crate::app::helpers::json_ld_helper::as_array(
        object_json.get("attachment").unwrap_or(&Value::Null),
    ) {
        if let Some(url) = media_parser::link_url(&attachment) {
            changes.links.push(url);
            continue;
        }
        if next.len() >= crate::models::status::MEDIA_ATTACHMENTS_LIMIT {
            break;
        }
        let Some(remote_url) = media_parser::remote_url(&attachment).filter(|url| !is_blank(url))
        else {
            continue;
        };

        let description = media_parser::description(&attachment);
        let thumbnail_remote_url = media_parser::thumbnail_remote_url(&attachment);
        let blurhash = media_parser::blurhash(&attachment)
            .and_then(Value::as_str)
            .map(str::to_owned);
        let focus = media_parser::focus(&attachment).and_then(|value| {
            let items = value.as_array()?;
            Some((items.first()?.as_f64()?, items.get(1)?.as_f64()?))
        });
        let content_type = media_parser::file_content_type(&attachment);
        let unsupported = content_type
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|mime| {
                !crate::models::media_attachment::supported_mime_types().contains(&mime)
            });

        let existing = previous
            .iter()
            .find(|row| row.remote_url == remote_url)
            .cloned();

        let (mut row, remote_changed) = match existing {
            Some(row) => (row, false),
            None => (
                MediaAttachmentRow::create_remote(
                    context.pool,
                    &crate::models::media_attachment::NewRemoteMediaAttachment {
                        account_id: account.id,
                        remote_url: remote_url.clone(),
                        thumbnail_remote_url: thumbnail_remote_url.clone(),
                        description: description.clone(),
                        focus,
                        blurhash: blurhash.clone(),
                    },
                )
                .await?,
                true,
            ),
        };

        if media_parser::significantly_changes(
            &attachment,
            row.description.as_deref(),
            row.thumbnail_remote_url.as_deref(),
            row.blurhash.as_deref(),
        ) {
            changes.media = true;
        }

        let thumbnail_changed = row.thumbnail_remote_url != thumbnail_remote_url;

        let saved = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "UPDATE media_attachments SET description = $2, thumbnail_remote_url = $3, \
             blurhash = $4, status_id = $5, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {}",
            crate::models::media_attachment::COLUMNS
        )))
        .bind(row.id)
        .bind(&description)
        .bind(&thumbnail_remote_url)
        .bind(&blurhash)
        .bind(status.id)
        .fetch_one(context.pool)
        .await?;
        row = saved;

        next.push((row, remote_changed, thumbnail_changed, unsupported || skip));
    }

    let next_ids: Vec<i64> = next.iter().map(|(row, _, _, _)| row.id).collect();
    if next_ids != previous_ids {
        changes.media = true;
    }

    sqlx::query("UPDATE statuses SET ordered_media_attachment_ids = $2 WHERE id = $1")
        .bind(status.id)
        .bind(&next_ids)
        .execute(context.pool)
        .await?;
    status.ordered_media_attachment_ids = Some(next_ids);

    Ok(next)
}

async fn download_media_files(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    next: &[(MediaAttachmentRow, bool, bool, bool)],
) -> AppResult<()> {
    for (row, remote_changed, thumbnail_changed, skip) in next {
        if *skip {
            continue;
        }
        let mut row = row.clone();
        if *remote_changed {
            let fetch = crate::models::concerns::remotable::Fetch {
                date: context.date,
                environment: context.environment,
                signer: None,
            };
            if row
                .download_file(context.pool, storage, fetch, context.binaries)
                .await?
                .is_err()
            {
                workers::perform_in(
                    context.redis,
                    workers::redownload_media(),
                    delay() as f64,
                    vec![serde_json::json!(row.id)],
                )
                .await?;
                continue;
            }
        }
        if *thumbnail_changed {
            let fetch = crate::models::concerns::remotable::Fetch {
                date: context.date,
                environment: context.environment,
                signer: None,
            };
            row.download_thumbnail(context.pool, storage, fetch, context.binaries)
                .await?;
        }
    }
    Ok(())
}

async fn update_poll(
    context: &mut Context<'_>,
    status: &mut StatusRow,
    account: &AccountRow,
    object_json: &Value,
    allow_significant_changes: bool,
    changes: &mut Changes,
) -> AppResult<Option<chrono::NaiveDateTime>> {
    use crate::app::lib::activitypub_poll_parser as poll_parser;

    let previous = match status.poll_id {
        Some(poll_id) => crate::models::poll::PollRow::find_optional(context.pool, poll_id).await?,
        None => None,
    };
    let previous_expires_at = previous.as_ref().and_then(|poll| poll.expires_at);

    if poll_parser::valid(object_json) {
        let options: Vec<String> = poll_parser::options(object_json)
            .iter()
            .map(crate::vendor::json_ld::context::json_to_string)
            .collect();
        let multiple = poll_parser::multiple(object_json);

        let significant = match &previous {
            Some(poll) => {
                let previous_options: Vec<Value> = poll
                    .options
                    .iter()
                    .map(|option| Value::String(option.clone()))
                    .collect();
                poll_parser::significantly_changes(object_json, &previous_options, poll.multiple)
            }
            None => false,
        };
        if significant {
            changes.poll = true;
        }
        if significant && !allow_significant_changes {
            return Ok(previous_expires_at);
        }

        let expires_at = poll_parser::expires_at(object_json, context.now.naive_utc());
        let voters_count = poll_parser::voters_count(object_json).and_then(Value::as_i64);
        let cached_tallies: Vec<i64> = poll_parser::cached_tallies(object_json)
            .iter()
            .map(|value| value.as_i64().unwrap_or(0))
            .collect();

        let poll = match previous {
            Some(poll) => {
                if changes.poll {
                    sqlx::query("DELETE FROM poll_votes WHERE poll_id = $1")
                        .bind(poll.id)
                        .execute(context.pool)
                        .await?;
                }
                sqlx::query_as::<_, crate::models::poll::PollRow>(sqlx::AssertSqlSafe(format!(
                    "UPDATE polls SET last_fetched_at = $2, options = $3, multiple = $4, \
                     expires_at = $5, voters_count = $6, cached_tallies = $7, \
                     votes_count = CASE WHEN $8 THEN 0 ELSE votes_count END, \
                     updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {}",
                    crate::models::poll::COLUMNS
                )))
                .bind(poll.id)
                .bind(context.now.naive_utc())
                .bind(&options)
                .bind(multiple)
                .bind(expires_at)
                .bind(voters_count)
                .bind(&cached_tallies)
                .bind(changes.poll)
                .fetch_one(context.pool)
                .await?
            }
            None => {
                crate::models::poll::PollRow::create(
                    context.pool,
                    crate::models::poll::NewPoll {
                        account_id: account.id,
                        status_id: status.id,
                        options,
                        cached_tallies,
                        expires_at,
                        hide_totals: false,
                        multiple,
                        voters_count,
                        votes_count: 0,
                    },
                )
                .await?
            }
        };

        sqlx::query("UPDATE statuses SET poll_id = $2 WHERE id = $1")
            .bind(status.id)
            .bind(poll.id)
            .execute(context.pool)
            .await?;
        status.poll_id = Some(poll.id);
    } else if let Some(poll) = previous {
        if !allow_significant_changes {
            return Ok(previous_expires_at);
        }
        sqlx::query("DELETE FROM polls WHERE id = $1")
            .bind(poll.id)
            .execute(context.pool)
            .await?;
        changes.poll = true;
        sqlx::query("UPDATE statuses SET poll_id = NULL WHERE id = $1")
            .bind(status.id)
            .execute(context.pool)
            .await?;
        status.poll_id = None;
    }

    Ok(previous_expires_at)
}

async fn update_immediate_attributes(
    context: &mut Context<'_>,
    status: &mut StatusRow,
    account: &AccountRow,
    parser: &StatusParser<'_>,
    changes: &Changes,
    edited_at: chrono::NaiveDateTime,
) -> AppResult<bool> {
    let formatting = crate::app::lib::formatting_context::PreloadedContext::load(
        context.pool,
        context.routes,
        context.tag_manager,
        &match parser.text() {
            Some(value) => crate::vendor::json_ld::context::json_to_string(value),
            None => String::new(),
        },
    )
    .await?;

    let text = crate::vendor::json_ld::context::json_to_string(&parser.processed_text(&formatting));
    let spoiler_text =
        crate::vendor::json_ld::context::json_to_string(&parser.processed_spoiler_text());
    let sensitive = account.sensitized_at.is_some()
        || !matches!(parser.sensitive(), Value::Null | Value::Bool(false));
    let language = parser.language();

    let text_changed = text != status.text
        && crate::app::lib::html_aware_formatter::to_s_remote(&status.text)
            != crate::app::lib::html_aware_formatter::to_s_remote(&text);
    let spoiler_changed = spoiler_text != status.spoiler_text;

    let significant =
        text_changed || spoiler_changed || changes.media || changes.poll || changes.quote;

    let next_edited_at = if significant {
        Some(edited_at)
    } else {
        status.edited_at
    };

    let saved = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "UPDATE statuses SET text = $2, spoiler_text = $3, sensitive = $4, language = $5, \
         edited_at = $6, updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {}",
        crate::models::status::COLUMNS
    )))
    .bind(status.id)
    .bind(&text)
    .bind(&spoiler_text)
    .bind(sensitive)
    .bind(&language)
    .bind(next_edited_at)
    .fetch_one(context.pool)
    .await?;
    *status = saved;

    Ok(significant)
}

async fn update_metadata(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    update: &Update<'_>,
    changes: &mut Changes,
) -> AppResult<()> {
    let Update {
        account,
        parser,
        object_json,
        request_id,
        ..
    } = *update;
    let mut raw_tags: Vec<String> = Vec::new();
    let mut raw_mentions: Vec<String> = Vec::new();
    let mut raw_tagged: Vec<String> = Vec::new();
    let mut raw_emojis: Vec<Value> = Vec::new();

    for tag in crate::app::helpers::json_ld_helper::as_array(
        object_json.get("tag").unwrap_or(&Value::Null),
    ) {
        let declared = tag.get("type").cloned().unwrap_or(Value::Null);
        let is = |wanted: &str| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                &declared,
                &Value::String(wanted.to_owned()),
            )
        };
        if is("Hashtag") {
            if let Some(name) = tag.get("name").and_then(Value::as_str) {
                if !is_blank(name) {
                    raw_tags.push(name.to_owned());
                }
            }
        } else if is("Mention") {
            if let Some(href) = tag.get("href").and_then(Value::as_str) {
                if !is_blank(href) {
                    raw_mentions.push(href.to_owned());
                }
            }
        } else if is("Emoji") {
            raw_emojis.push(tag.clone());
        } else if is("FeaturedCollection") {
            if let Some(id) = tag.get("id").and_then(Value::as_str) {
                raw_tagged.push(id.to_owned());
            }
        }
    }

    update_tags(context, status, account, &raw_tags).await?;
    update_tagged_objects(context, status, &raw_tagged, request_id).await?;
    update_mentions(context, storage, status, &raw_mentions, request_id).await?;
    update_emojis(context, storage, account, &raw_emojis).await?;
    update_quote(context, status, account, parser, changes).await?;
    Ok(())
}

async fn update_tags(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    raw_tags: &[String],
) -> AppResult<()> {
    let previous: Vec<i64> =
        sqlx::query_scalar("SELECT tag_id FROM statuses_tags WHERE status_id = $1 ORDER BY tag_id")
            .bind(status.id)
            .fetch_all(context.pool)
            .await?;

    let mut current: Vec<i64> = Vec::new();
    for name in raw_tags {
        let found = match crate::models::tag::TagRow::find_or_create_by_names_indexed(
            context.pool,
            context.redis,
            &[name.as_str()],
        )
        .await
        {
            Ok(found) => found,
            Err(AppError::Validation(_)) => Vec::new(),
            Err(error) => return Err(error),
        };
        for tag in found {
            if !current.contains(&tag.id) {
                current.push(tag.id);
            }
        }
    }

    sqlx::query("DELETE FROM statuses_tags WHERE status_id = $1 AND NOT (tag_id = ANY($2))")
        .bind(status.id)
        .bind(&current)
        .execute(context.pool)
        .await?;
    for tag_id in &current {
        sqlx::query(
            "INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(status.id)
        .bind(tag_id)
        .execute(context.pool)
        .await?;
    }

    if !status.is_distributable() {
        return Ok(());
    }

    for tag_id in current.iter().filter(|id| !previous.contains(id)) {
        if let Some(featured) = crate::models::featured_tag::FeaturedTag::find_by_pair(
            context.pool,
            account.id,
            *tag_id,
        )
        .await?
        {
            featured.increment(context.pool, status.created_at).await?;
        }
    }
    for tag_id in previous.iter().filter(|id| !current.contains(id)) {
        if let Some(featured) = crate::models::featured_tag::FeaturedTag::find_by_pair(
            context.pool,
            account.id,
            *tag_id,
        )
        .await?
        {
            featured
                .decrement(context.pool, status.id, status.created_at)
                .await?;
        }
    }
    Ok(())
}

async fn update_tagged_objects(
    context: &mut Context<'_>,
    status: &StatusRow,
    raw_tagged: &[String],
    request_id: Option<&str>,
) -> AppResult<()> {
    let mut unresolved: Vec<String> = Vec::new();
    let mut uris: Vec<String> = Vec::new();

    for url in raw_tagged {
        let mut collection_id = crate::app::lib::activitypub_tag_manager::uri_to_resource(
            context.pool,
            Some(url),
            crate::app::lib::activitypub_tag_manager::ResourceKind::Collection,
            context.tag_manager,
            context.ostatus,
        )
        .await?
        .map(|resolved| resolved.id);

        if collection_id.is_none() {
            match crate::app::services::activitypub_fetch_remote_featured_collection_service::call(
                context, url, None, None, request_id,
            )
            .await
            {
                Ok(Some(collection)) => collection_id = Some(collection.id),
                Ok(None) => {}
                Err(_) => {
                    if !unresolved.contains(url) {
                        unresolved.push(url.clone());
                    }
                    continue;
                }
            }
        }

        let Some(collection_id) = collection_id else {
            continue;
        };
        let collection =
            crate::models::collection::Collection::find(context.pool, collection_id).await?;
        let Some(uri) = context.uris.uri_for(
            &crate::app::lib::activitypub_tag_manager::Target::FeaturedCollection {
                id: collection.id,
                account_id: collection.account_id,
                local: collection.local,
                uri: collection.uri.clone(),
                url: collection.url.clone(),
            },
        ) else {
            continue;
        };

        if uris.contains(&uri) {
            continue;
        }
        uris.push(uri.clone());

        sqlx::query(
            "INSERT INTO tagged_objects \
             (status_id, uri, ap_type, object_type, object_id, created_at, updated_at) \
             VALUES ($1, $2, 'FeaturedCollection', 'Collection', $3, \
                     (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (status_id, uri) DO UPDATE SET object_type = EXCLUDED.object_type, \
                 object_id = EXCLUDED.object_id, ap_type = EXCLUDED.ap_type, \
                 updated_at = (now() AT TIME ZONE 'UTC')",
        )
        .bind(status.id)
        .bind(&uri)
        .bind(collection_id)
        .execute(context.pool)
        .await?;
    }

    sqlx::query("DELETE FROM tagged_objects WHERE status_id = $1 AND NOT (uri = ANY($2))")
        .bind(status.id)
        .bind(&uris)
        .execute(context.pool)
        .await?;

    for uri in unresolved {
        workers::perform_in(
            context.redis,
            workers::tagged_collection_resolve(),
            delay() as f64,
            vec![
                serde_json::json!(status.id),
                serde_json::json!(uri),
                serde_json::json!({ "request_id": request_id }),
            ],
        )
        .await?;
    }
    Ok(())
}

async fn update_mentions(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &StatusRow,
    raw_mentions: &[String],
    request_id: Option<&str>,
) -> AppResult<()> {
    let mut unresolved: Vec<String> = Vec::new();
    let mut current: Vec<i64> = Vec::new();

    for href in raw_mentions {
        let mut account_id = crate::app::lib::activitypub_tag_manager::uri_to_resource(
            context.pool,
            Some(href),
            crate::app::lib::activitypub_tag_manager::ResourceKind::Account,
            context.tag_manager,
            context.ostatus,
        )
        .await?
        .map(|resolved| resolved.id);

        if account_id.is_none() {
            let fetched = Box::pin(
                crate::app::services::activitypub_fetch_remote_account_service::call(
                    context,
                    storage,
                    href,
                    &crate::app::services::activitypub_fetch_remote_account_service::Options {
                        suppress_errors: true,
                        request_id: request_id.map(str::to_owned),
                        ..Default::default()
                    },
                ),
            )
            .await?;
            match fetched {
                Ok(Some(account)) => account_id = Some(account.id),
                Ok(None) => {}
                Err(_) => {
                    if !unresolved.contains(href) {
                        unresolved.push(href.clone());
                    }
                    continue;
                }
            }
        }

        if let Some(account_id) = account_id {
            if !current.contains(&account_id) {
                current.push(account_id);
            }
        }
    }

    for account_id in &current {
        sqlx::query(
            "INSERT INTO mentions (status_id, account_id, silent, created_at, updated_at) \
             VALUES ($1, $2, FALSE, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (status_id, account_id) DO UPDATE SET silent = FALSE, \
                 updated_at = (now() AT TIME ZONE 'UTC')",
        )
        .bind(status.id)
        .bind(account_id)
        .execute(context.pool)
        .await?;
    }

    sqlx::query(
        "UPDATE mentions SET silent = TRUE WHERE status_id = $1 AND NOT (account_id = ANY($2))",
    )
    .bind(status.id)
    .bind(&current)
    .execute(context.pool)
    .await?;

    for uri in unresolved {
        workers::perform_in(
            context.redis,
            workers::mention_resolve(),
            delay() as f64,
            vec![
                serde_json::json!(status.id),
                serde_json::json!(uri),
                serde_json::json!({ "request_id": request_id }),
            ],
        )
        .await?;
    }
    Ok(())
}

async fn update_emojis(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    raw_emojis: &[Value],
) -> AppResult<()> {
    if crate::models::domain_block::rejects_media_db(context.pool, account.domain.as_deref())
        .await?
    {
        return Ok(());
    }
    for tag in raw_emojis {
        crate::models::custom_emoji::CustomEmojiRow::process_remote_tag(
            context.pool,
            context.redis,
            storage,
            crate::models::concerns::remotable::Fetch {
                date: context.date,
                environment: context.environment,
                signer: None,
            },
            account.domain.as_deref(),
            tag,
        )
        .await?;
    }
    Ok(())
}

async fn update_quote(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    parser: &StatusParser<'_>,
    changes: &mut Changes,
) -> AppResult<()> {
    let quote_uri = match parser.quote_uri() {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    };
    let existing = crate::models::quote::Quote::find_by_status(context.pool, status.id).await?;

    if parser.is_quote() {
        let approval_uri = approval_uri(context, parser);

        match existing {
            Some(quote) => {
                let quoted_uri = match quote.quoted_status_id {
                    Some(id) => sqlx::query_scalar::<_, Option<String>>(
                        "SELECT uri FROM statuses WHERE id = $1",
                    )
                    .bind(id)
                    .fetch_optional(context.pool)
                    .await?
                    .flatten(),
                    None => None,
                };

                if quoted_uri.is_some() && quoted_uri != quote_uri {
                    // Revoked while it still can be, then destroyed.
                    let quote =
                        match crate::app::services::revoke_quote_service::Revocation::of_inbound(
                            context,
                            quote.clone(),
                        )
                        .await?
                        {
                            Some(revocation) => {
                                revocation.apply(context.pool, context.redis).await?
                            }
                            None => quote,
                        };
                    quote.destroy(context.pool).await?;
                    insert_quote(context, status, account, parser).await?;
                    changes.quote = true;
                } else if quote
                    .approval_uri
                    .as_deref()
                    .is_some_and(|uri| Some(uri) != approval_uri.as_deref())
                {
                    let was = quote.state;
                    let quote = sqlx::query_as::<_, crate::models::quote::Quote>(
                        sqlx::AssertSqlSafe(format!(
                            "UPDATE quotes SET approval_uri = NULL, state = $2, legacy = $3, \
                             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {}",
                            crate::models::quote::COLUMNS
                        )),
                    )
                    .bind(quote.id)
                    .bind(crate::models::quote::State::Pending.value())
                    .bind(parser.legacy_quote())
                    .fetch_one(context.pool)
                    .await?;
                    quote.apply_counter_change(context.pool, was).await?;
                }
            }
            None => {
                insert_quote(context, status, account, parser).await?;
                changes.quote = true;
            }
        }
    } else if let Some(quote) = existing {
        quote.destroy(context.pool).await?;
        changes.quote = true;
    }

    Ok(())
}

async fn update_quote_approval(
    context: &mut Context<'_>,
    status: &StatusRow,
    parser: &StatusParser<'_>,
) -> AppResult<()> {
    let quote_uri = match parser.quote_uri() {
        Some(Value::String(uri)) => uri,
        _ => return Ok(()),
    };
    let Some(quote) = crate::models::quote::Quote::find_by_status(context.pool, status.id).await?
    else {
        return Ok(());
    };

    if let Some(quoted_status_id) = quote.quoted_status_id {
        let quoted = StatusRow::find(context.pool, quoted_status_id).await?;
        if quoted.uri.as_deref() != Some(quote_uri.as_str()) || quoted.is_local() {
            return Ok(());
        }
    }

    let approval = approval_uri(context, parser);
    if quote
        .approval_uri
        .as_deref()
        .is_some_and(|uri| Some(uri) != approval.as_deref())
    {
        sqlx::query(
            "UPDATE quotes SET approval_uri = NULL, state = $2, legacy = $3, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(quote.id)
        .bind(crate::models::quote::State::Pending.value())
        .bind(parser.legacy_quote())
        .execute(context.pool)
        .await?;
    }
    Ok(())
}

fn approval_uri(context: &Context<'_>, parser: &StatusParser<'_>) -> Option<String> {
    let uri = match parser.quote_approval_uri() {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    };
    uri.filter(|uri| {
        !crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(uri))
            && !context.tag_manager.local_url(uri)
    })
}

async fn insert_quote(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    parser: &StatusParser<'_>,
) -> AppResult<()> {
    let state = if parser.deleted_quote() {
        crate::models::quote::State::Deleted
    } else {
        crate::models::quote::State::Pending
    };
    sqlx::query(
        "INSERT INTO quotes (account_id, status_id, legacy, state, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(account.id)
    .bind(status.id)
    .bind(parser.legacy_quote())
    .bind(state.value())
    .execute(context.pool)
    .await?;
    Ok(())
}

async fn record_previous_edit(context: &mut Context<'_>, status: &StatusRow) -> AppResult<bool> {
    let has_edits: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM status_edits WHERE status_id = $1)")
            .bind(status.id)
            .fetch_one(context.pool)
            .await?;
    Ok(!has_edits)
}

async fn create_edits(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    record_previous: bool,
    significant: bool,
) -> AppResult<()> {
    if !significant {
        return Ok(());
    }

    if record_previous {
        snapshot(context, status, account, Some(status.created_at), None).await?;
    }
    snapshot(context, status, account, None, Some(account.id)).await?;
    Ok(())
}

async fn snapshot(
    context: &mut Context<'_>,
    status: &StatusRow,
    account: &AccountRow,
    at_time: Option<chrono::NaiveDateTime>,
    account_id: Option<i64>,
) -> AppResult<()> {
    let attachments = MediaAttachmentRow::for_status(context.pool, status.id).await?;
    let all_ids: Vec<i64> = attachments.iter().map(|row| row.id).collect();
    let descriptions: HashMap<i64, Option<String>> = attachments
        .iter()
        .map(|row| (row.id, row.description.clone()))
        .collect();
    let poll_options = match status.poll_id {
        Some(poll_id) => crate::models::poll::PollRow::find_optional(context.pool, poll_id)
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
            rate_limit: false,
        },
        account.is_local(),
        context.now.timestamp(),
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
    let Some(poll) = crate::models::poll::PollRow::find_optional(context.pool, poll_id).await?
    else {
        return Ok(());
    };
    let Some(expires_at) = poll.expires_at else {
        return Ok(());
    };

    let has_votes: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM poll_votes WHERE poll_id = $1)")
            .bind(poll.id)
            .fetch_one(context.pool)
            .await?;
    if !has_votes {
        return Ok(());
    }

    if previous_expires_at.is_some_and(|previous| previous < context.now.naive_utc()) {
        return Ok(());
    }

    workers::perform_in(
        context.redis,
        workers::poll_expiration_notify(),
        ((expires_at.and_utc().timestamp() + POLL_NOTIFY_DELAY) - context.now.timestamp()) as f64,
        vec![serde_json::json!(poll.id)],
    )
    .await?;
    Ok(())
}

async fn reset_preview_card(
    context: &mut Context<'_>,
    status: &StatusRow,
    link: Option<&String>,
) -> AppResult<()> {
    sqlx::query("DELETE FROM preview_cards_statuses WHERE status_id = $1")
        .bind(status.id)
        .execute(context.pool)
        .await?;
    workers::perform_in(
        context.redis,
        workers::link_crawl(),
        crate::vendor::secure_random::random_below(CRAWL_DELAY) as f64,
        vec![serde_json::json!(status.id), serde_json::json!(link)],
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
    Ok(())
}

async fn forward_activity(
    context: &mut Context<'_>,
    account: &AccountRow,
    status: &StatusRow,
    forwardable_json: Option<&Value>,
) -> AppResult<()> {
    let Some(forwardable_json) = forwardable_json.filter(|json| present(json)) else {
        return Ok(());
    };
    crate::app::lib::activitypub::forwarder::forward_if_forwardable(
        context.pool,
        context.redis,
        account.id,
        forwardable_json,
        status.id,
        status.visibility,
    )
    .await?;
    Ok(())
}

fn delay() -> i64 {
    PROCESSING_DELAY_MIN
        + crate::vendor::secure_random::random_below(PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN)
}
