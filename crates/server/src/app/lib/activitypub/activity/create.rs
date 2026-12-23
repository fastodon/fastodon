use crate::vendor::ruby_json::truthy;
use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use super::Activity;
use crate::app::lib::activitypub::parser::status_parser::{ParserOptions, StatusParser};
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::{StatusRow, Visibility};

pub const DISTRIBUTE_DELAY: i64 = 60;

pub const PROCESSING_DELAY_MIN: i64 = 30;

pub const PROCESSING_DELAY_MAX: i64 = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Rejected,
    DeletedFirst,
    PollVote,
    Existing(i64),
    Created(i64),
}

struct Processed {
    tags: Vec<i64>,
    mentions: Vec<(i64, bool)>,
    tagged_objects: Vec<(String, Option<i64>, Option<String>)>,
    unresolved_mentions: Vec<String>,
    unresolved_collections: Vec<String>,
    silenced_account_ids: Vec<i64>,
    quote_uri: Option<String>,
    quote_approval_uri: Option<String>,
    has_quote: bool,
    legacy_quote: bool,
    deleted_quote: bool,
    poll_id: Option<i64>,
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &mut Activity,
) -> AppResult<Outcome> {
    let account = crate::models::account::find(context.pool, activity.account().id).await?;
    account
        .schedule_refresh_if_stale(context.pool, context.redis, context.now.timestamp())
        .await?;

    activity.dereference_object(context).await?;

    let activity = &*activity;
    let object_uri = activity.object_uri();

    if activity.unsupported_object_type()
        || crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
            &account.uri,
            object_uri.as_deref(),
        )
        .unwrap_or(true)
        || tombstone_exists(context, object_uri.as_deref()).await?
        || !related_to_local_activity(context, activity, &account).await?
    {
        tracing::info!("{}", activity.rejection_message());
        return Ok(Outcome::Rejected);
    }

    let Some(object_uri) = object_uri else {
        tracing::info!("{}", activity.rejection_message());
        return Ok(Outcome::Rejected);
    };

    let mut locked_redis = context.redis.clone();
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("create:{object_uri}"),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || locked(verifier, context, storage, activity, &account, &object_uri),
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    outcome
        .transpose()?
        .ok_or_else(|| AppError::Internal("create lock was not held".to_owned()))
}

async fn locked<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &AccountRow,
    object_uri: &str,
) -> AppResult<Outcome> {
    if activity
        .delete_arrived_first(context.redis, object_uri)
        .await?
    {
        return Ok(Outcome::DeletedFirst);
    }
    if poll_vote(context, activity, account).await? {
        return Ok(Outcome::PollVote);
    }

    if let Some((existing, owner)) = find_existing_status(context, activity, object_uri).await? {
        if owner != account.id {
            return Ok(Outcome::Rejected);
        }
        if let Some(delivered_to) = activity.options().delivered_to_account_id {
            postprocess_audience_and_deliver(context, account, existing, delivered_to).await?;
        }
        return Ok(Outcome::Existing(existing));
    }

    process_status(verifier, context, storage, activity, account, object_uri).await
}

async fn process_status<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &AccountRow,
    object_uri: &str,
) -> AppResult<Outcome> {
    let options = parser_options(context, account);
    let object = activity.object().clone();
    let json = activity.json().clone();
    let parser = StatusParser::new(&json, Some(&object), &options);

    let (attachments, links) =
        process_attachments(context, storage, account, parser.object()).await?;
    let attachment_ids: Vec<i64> = attachments
        .iter()
        .take(crate::models::status::MEDIA_ATTACHMENTS_LIMIT)
        .map(|attachment| attachment.id)
        .collect();

    let text = {
        let formatting = crate::app::lib::formatting_context::PreloadedContext::load(
            context.pool,
            context.routes,
            context.tag_manager,
            &raw_text(&parser),
        )
        .await?;
        parser.processed_text(&formatting)
    };

    let thread_id = replied_to_status(context, activity, parser.object()).await?;
    let conversation_id = conversation_from_uri(
        context,
        parser.object().get("conversation").and_then(Value::as_str),
    )
    .await?;

    let mut processed = Processed {
        tags: Vec::new(),
        mentions: Vec::new(),
        tagged_objects: Vec::new(),
        unresolved_mentions: Vec::new(),
        unresolved_collections: Vec::new(),
        silenced_account_ids: Vec::new(),
        quote_uri: None,
        quote_approval_uri: None,
        has_quote: false,
        legacy_quote: false,
        deleted_quote: false,
        poll_id: None,
    };

    process_tags(
        context,
        storage,
        activity,
        account,
        parser.object(),
        &mut processed,
    )
    .await?;
    process_quote(context, &parser, &mut processed);

    let mut visibility = parser.visibility();
    process_audience(context, activity, &mut processed, &mut visibility).await?;

    let created_at = parser.created_at();
    let edited_at = parser
        .edited_at()
        .filter(|edited| Some(*edited) != created_at);

    let status = StatusRow::create(
        context.pool,
        context.redis,
        crate::models::status::NewStatus {
            account_id: account.id,
            text: crate::vendor::json_ld::context::json_to_string(&text),
            spoiler_text: crate::vendor::json_ld::context::json_to_string(
                &parser.processed_spoiler_text(),
            ),
            visibility: visibility.as_i32(),
            sensitive: account.sensitized_at.is_some() || truthy(parser.sensitive()),
            language: parser.language(),
            in_reply_to_id: thread_id,
            reblog_of_id: None,
            uri: parser.uri().or_else(|| Some(object_uri.to_owned())),
            url: parser.url().or_else(|| parser.uri()),
            application_id: None,
            poll_id: None,
            ordered_media_attachment_ids: Some(attachment_ids.clone()),
            with_quote: processed.has_quote,
            quote_approval_policy: parser.quote_policy() as i32,
            created_at,
            override_timestamps: activity.options().override_timestamps,
            rate_limit: false,
        },
    )
    .await?;

    if let Some(conversation_id) = conversation_id {
        sqlx::query("UPDATE statuses SET conversation_id = $2 WHERE id = $1")
            .bind(status.id)
            .bind(conversation_id)
            .execute(context.pool)
            .await?;
    }
    if let Some(edited_at) = edited_at {
        sqlx::query("UPDATE statuses SET edited_at = $2 WHERE id = $1")
            .bind(status.id)
            .bind(edited_at)
            .execute(context.pool)
            .await?;
    }

    for attachment_id in &attachment_ids {
        sqlx::query("UPDATE media_attachments SET status_id = $2 WHERE id = $1")
            .bind(attachment_id)
            .bind(status.id)
            .execute(context.pool)
            .await?;
    }

    process_poll(context, account, &status, parser.object(), &mut processed).await?;
    let mut quote = attach_quote(context, account, &status, &processed).await?;
    attach_tags(context, account, &status, &processed).await?;
    attach_tagged_objects(context, &status, &processed).await?;
    attach_mentions(context, &status, &processed).await?;
    attach_counts(context, &status, &parser).await?;

    resolve_thread(context, activity, &status, parser.object()).await?;
    resolve_unresolved(context, activity, &status, &processed).await?;
    fetch_replies(context, activity, &status, parser.object()).await?;
    if let Some(quote) = quote.as_mut() {
        let prefetched = prefetched_quoted_object(activity, account, &parser);
        verify_quote(
            verifier, context, storage, activity, quote, &processed, prefetched,
        )
        .await?;
    }
    distribute(context, activity, &status, &processed, links.first()).await?;
    forward_for_reply(context, activity, account, &status, thread_id).await?;

    Ok(Outcome::Created(status.id))
}

pub(crate) fn parser_options(context: &Context<'_>, account: &AccountRow) -> ParserOptions {
    ParserOptions {
        followers_collection: Some(account.followers_url.clone()),
        following_collection: Some(account.following_url.clone()),
        actor_uri: context.uris.uri_for(
            &crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(account),
            ),
        ),
    }
}

fn raw_text(parser: &StatusParser<'_>) -> String {
    match parser.text() {
        Some(value) => crate::vendor::json_ld::context::json_to_string(value),
        None => String::new(),
    }
}

async fn tombstone_exists(context: &Context<'_>, uri: Option<&str>) -> AppResult<bool> {
    let Some(uri) = uri else {
        return Ok(false);
    };
    crate::models::tombstone::Tombstone::exists_by_uri(context.pool, uri).await
}

async fn find_existing_status(
    context: &Context<'_>,
    activity: &Activity,
    object_uri: &str,
) -> AppResult<Option<(i64, i64)>> {
    let mut found = activity
        .status_from_uri(
            context.pool,
            Some(object_uri),
            context.tag_manager,
            context.ostatus,
        )
        .await?;

    if found.is_none() {
        if let Some(atom_uri) = activity.object().get("atomUri").and_then(Value::as_str) {
            if !is_blank(atom_uri) {
                found = sqlx::query_scalar::<_, i64>(
                    "SELECT id FROM statuses WHERE deleted_at IS NULL AND uri = $1 \
                         ORDER BY id DESC LIMIT 1",
                )
                .bind(atom_uri)
                .fetch_optional(context.pool)
                .await?;
            }
        }
    }

    let Some(status_id) = found else {
        return Ok(None);
    };
    let owner = sqlx::query_scalar::<_, i64>("SELECT account_id FROM statuses WHERE id = $1")
        .bind(status_id)
        .fetch_one(context.pool)
        .await?;

    Ok(Some((status_id, owner)))
}

async fn postprocess_audience_and_deliver(
    context: &mut Context<'_>,
    account: &AccountRow,
    status_id: i64,
    delivered_to: i64,
) -> AppResult<()> {
    let existing =
        crate::models::mention::Mention::find_by_pair(context.pool, delivered_to, status_id)
            .await?;
    if existing.is_some() {
        return Ok(());
    }

    crate::models::mention::Mention::create(context.pool, delivered_to, status_id, true).await?;

    let visibility = sqlx::query_scalar::<_, i32>("SELECT visibility FROM statuses WHERE id = $1")
        .bind(status_id)
        .fetch_one(context.pool)
        .await?;
    if Visibility::from_i32(visibility) == Some(Visibility::Direct) {
        sqlx::query(
            "UPDATE statuses SET visibility = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1",
        )
        .bind(status_id)
        .bind(Visibility::Limited.as_i32())
        .execute(context.pool)
        .await?;
        crate::models::concerns::status::search_concern::queue_indexes(context.redis, status_id)
            .await?;
    }

    let recipient = crate::models::account::find(context.pool, delivered_to).await?;
    if !recipient
        .is_following(context.pool, None, account.id)
        .await?
    {
        return Ok(());
    }

    workers::perform_async(
        context.redis,
        workers::feed_insert(),
        vec![
            serde_json::json!(status_id),
            serde_json::json!(delivered_to),
            serde_json::json!("home"),
        ],
    )
    .await?;
    Ok(())
}

fn audience(activity: &Activity, object: &Value, key: &str) -> Vec<String> {
    let source = match object.get(key) {
        Some(value) if !value.is_null() => value.clone(),
        _ => activity.json().get(key).cloned().unwrap_or(Value::Null),
    };
    crate::app::helpers::json_ld_helper::as_array(&source)
        .iter()
        .filter_map(
            |item| match crate::app::helpers::json_ld_helper::value_or_id(item) {
                Some(Value::String(uri)) => Some(uri),
                _ => None,
            },
        )
        .collect()
}

async fn process_audience(
    context: &mut Context<'_>,
    activity: &Activity,
    processed: &mut Processed,
    visibility: &mut Visibility,
) -> AppResult<()> {
    let mut uris = audience(activity, activity.object(), "to");
    for uri in audience(activity, activity.object(), "cc") {
        if !uris.contains(&uri) {
            uris.push(uri);
        }
    }

    let mut in_audience: Vec<i64> = Vec::new();
    for uri in &uris {
        if crate::app::lib::activitypub_tag_manager::public_collection(Some(uri)) {
            continue;
        }
        if let Some(id) = activity
            .account_from_uri(
                context.pool,
                Some(uri),
                context.tag_manager,
                context.ostatus,
            )
            .await?
        {
            if !in_audience.contains(&id) {
                in_audience.push(id);
            }
        }
    }

    if let Some(delivered_to) = activity.options().delivered_to_account_id {
        if !in_audience.contains(&delivered_to) {
            in_audience.push(delivered_to);
        }
    }

    for account_id in &in_audience {
        if processed
            .mentions
            .iter()
            .any(|(mention_id, _)| mention_id == account_id)
        {
            continue;
        }
        processed.mentions.push((*account_id, true));
        if *visibility == Visibility::Direct {
            *visibility = Visibility::Limited;
        }
    }

    let mut silenced = Vec::new();
    for (account_id, _) in &processed.mentions {
        if in_audience.contains(account_id) {
            continue;
        }
        let mentioned = crate::models::account::find(context.pool, *account_id).await?;
        if mentioned.is_local() {
            silenced.push(*account_id);
        }
    }
    processed.silenced_account_ids = silenced;

    Ok(())
}

async fn process_tags(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &AccountRow,
    object: &Value,
    processed: &mut Processed,
) -> AppResult<()> {
    let Some(tags) = object.get("tag").filter(|value| !value.is_null()) else {
        return Ok(());
    };

    for tag in crate::app::helpers::json_ld_helper::as_array(tags) {
        let declared = tag.get("type").cloned().unwrap_or(Value::Null);
        let is = |wanted: &str| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                &declared,
                &Value::String(wanted.to_owned()),
            )
        };

        if is("Hashtag") {
            process_hashtag(context, &tag, processed).await?;
        } else if is("Mention") {
            process_mention(context, storage, activity, &tag, processed).await?;
        } else if is("Emoji") {
            process_emoji(context, storage, account, &tag).await?;
        } else if is("FeaturedCollection") {
            process_tagged_collection(context, activity, &tag, processed).await?;
        }
    }

    Ok(())
}

async fn process_hashtag(
    context: &mut Context<'_>,
    tag: &Value,
    processed: &mut Processed,
) -> AppResult<()> {
    let Some(name) = tag
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !is_blank(name))
    else {
        return Ok(());
    };

    let tags = crate::models::tag::TagRow::find_or_create_by_names_indexed(
        context.pool,
        context.redis,
        &[name],
    )
    .await?;
    for found in tags {
        if !processed.tags.contains(&found.id) {
            processed.tags.push(found.id);
        }
    }
    Ok(())
}

async fn process_mention(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    tag: &Value,
    processed: &mut Processed,
) -> AppResult<()> {
    let Some(href) = tag
        .get("href")
        .and_then(Value::as_str)
        .filter(|href| !is_blank(href))
    else {
        return Ok(());
    };

    let mut account_id = activity
        .account_from_uri(
            context.pool,
            Some(href),
            context.tag_manager,
            context.ostatus,
        )
        .await?;

    if account_id.is_none() {
        let fetched = Box::pin(
            crate::app::services::activitypub_fetch_remote_account_service::call(
                context,
                storage,
                href,
                &crate::app::services::activitypub_fetch_remote_account_service::Options {
                    suppress_errors: true,
                    request_id: activity.options().request_id.clone(),
                    ..Default::default()
                },
            ),
        )
        .await?;
        match fetched {
            Ok(Some(account)) => account_id = Some(account.id),
            Ok(None) => {}
            Err(_) => {
                processed.unresolved_mentions.push(href.to_owned());
                return Ok(());
            }
        }
    }

    let Some(account_id) = account_id else {
        return Ok(());
    };
    if !processed
        .mentions
        .iter()
        .any(|(existing, _)| *existing == account_id)
    {
        processed.mentions.push((account_id, false));
    }
    Ok(())
}

async fn process_emoji(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    tag: &Value,
) -> AppResult<()> {
    if skip_download(context, account).await? {
        return Ok(());
    }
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
    .await
}

async fn process_tagged_collection(
    context: &mut Context<'_>,
    activity: &Activity,
    tag: &Value,
    processed: &mut Processed,
) -> AppResult<()> {
    let Some(id) = tag
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !is_blank(id))
    else {
        return Ok(());
    };

    let mut collection_id = activity
        .collection_from_uri(context.pool, Some(id), context.tag_manager, context.ostatus)
        .await?;

    if collection_id.is_none() {
        let fetched =
            crate::app::services::activitypub_fetch_remote_featured_collection_service::call(
                context,
                id,
                None,
                None,
                activity.options().request_id.as_deref(),
            )
            .await;
        match fetched {
            Ok(Some(collection)) => collection_id = Some(collection.id),
            Ok(None) => {}
            Err(_) => {
                processed.unresolved_collections.push(id.to_owned());
                return Ok(());
            }
        }
    }

    let Some(collection_id) = collection_id else {
        return Ok(());
    };
    let collection =
        crate::models::collection::Collection::find(context.pool, collection_id).await?;
    crate::models::account::find(context.pool, collection.account_id).await?;
    let uri = context.uris.uri_for(
        &crate::app::lib::activitypub_tag_manager::Target::FeaturedCollection {
            id: collection.id,
            account_id: collection.account_id,
            local: collection.local,
            uri: collection.uri.clone(),
            url: collection.url.clone(),
        },
    );

    processed
        .tagged_objects
        .push(("FeaturedCollection".to_owned(), Some(collection_id), uri));
    Ok(())
}

fn process_quote(context: &Context<'_>, parser: &StatusParser<'_>, processed: &mut Processed) {
    processed.quote_uri = match parser.quote_uri() {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    };
    if !parser.is_quote() {
        return;
    }

    processed.has_quote = true;
    processed.legacy_quote = parser.legacy_quote();
    processed.deleted_quote = parser.deleted_quote();

    let approval = match parser.quote_approval_uri() {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    };
    processed.quote_approval_uri = approval.filter(|uri| {
        !crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(uri))
            && !context.tag_manager.local_url(uri)
    });
}

async fn attach_quote(
    context: &mut Context<'_>,
    account: &AccountRow,
    status: &StatusRow,
    processed: &Processed,
) -> AppResult<Option<crate::models::quote::Quote>> {
    if !processed.has_quote {
        return Ok(None);
    }

    let state = if processed.deleted_quote {
        crate::models::quote::State::Deleted
    } else {
        crate::models::quote::State::Pending
    };

    let quote = sqlx::query_as::<_, crate::models::quote::Quote>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO quotes (account_id, status_id, legacy, state, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         RETURNING {}",
        crate::models::quote::COLUMNS
    )))
    .bind(account.id)
    .bind(status.id)
    .bind(processed.legacy_quote)
    .bind(state.value())
    .fetch_one(context.pool)
    .await?;
    Ok(Some(quote))
}

fn prefetched_quoted_object(
    activity: &Activity,
    account: &AccountRow,
    parser: &StatusParser<'_>,
) -> Option<String> {
    let quoted_object = parser.quoted_object().unwrap_or(Value::Null);
    let parent_context = activity.json().get("@context").unwrap_or(&Value::Null);
    crate::app::helpers::json_ld_helper::safe_prefetched_embed(
        &account.uri,
        &quoted_object,
        parent_context,
    )
    .map(|value| value.to_string())
}

async fn verify_quote<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    quote: &mut crate::models::quote::Quote,
    processed: &Processed,
    prefetched: Option<String>,
) -> AppResult<()> {
    let result = Box::pin(
        crate::app::services::activitypub_verify_quote_service::call(
            verifier,
            context,
            storage,
            quote,
            processed.quote_approval_uri.as_deref(),
            &crate::app::services::activitypub_verify_quote_service::Options {
                fetchable_quoted_uri: processed.quote_uri.clone(),
                prefetched_quoted_object: prefetched,
                request_id: activity.options().request_id.clone(),
                depth: Some(activity.options().depth),
                ..Default::default()
            },
            None,
        ),
    )
    .await;
    match result {
        Ok(()) => Ok(()),
        Err(AppError::Internal(_)) if processed.quote_uri.is_some() => {
            workers::perform_in(
                context.redis,
                workers::worker("ActivityPub::RefetchAndVerifyQuoteWorker")
                    .expect("registered quote verification worker"),
                (PROCESSING_DELAY_MIN
                    + crate::vendor::secure_random::random_below(
                        PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN,
                    )) as f64,
                vec![
                    serde_json::json!(quote.id),
                    serde_json::json!(processed.quote_uri),
                    serde_json::json!({
                        "request_id": activity.options().request_id,
                        "approval_uri": processed.quote_approval_uri,
                    }),
                ],
            )
            .await?;
            Ok(())
        }
        Err(error) => Err(error),
    }
}

async fn process_poll(
    context: &mut Context<'_>,
    account: &AccountRow,
    status: &StatusRow,
    object: &Value,
    processed: &mut Processed,
) -> AppResult<()> {
    use crate::app::lib::activitypub_poll_parser as poll_parser;
    if !poll_parser::valid(object) {
        return Ok(());
    }

    let poll = crate::models::poll::PollRow::create(
        context.pool,
        crate::models::poll::NewPoll {
            account_id: account.id,
            status_id: status.id,
            options: poll_parser::options(object)
                .iter()
                .map(crate::vendor::json_ld::context::json_to_string)
                .collect(),
            cached_tallies: poll_parser::cached_tallies(object)
                .iter()
                .map(|value| value.as_i64().unwrap_or(0))
                .collect(),
            expires_at: poll_parser::expires_at(object, context.now.naive_utc()),
            hide_totals: false,
            multiple: poll_parser::multiple(object),
            voters_count: poll_parser::voters_count(object).and_then(Value::as_i64),
            votes_count: 0,
        },
    )
    .await?;

    sqlx::query("UPDATE statuses SET poll_id = $2 WHERE id = $1")
        .bind(status.id)
        .bind(poll.id)
        .execute(context.pool)
        .await?;

    processed.poll_id = Some(poll.id);
    Ok(())
}

async fn attach_tags(
    context: &mut Context<'_>,
    account: &AccountRow,
    status: &StatusRow,
    processed: &Processed,
) -> AppResult<()> {
    let mut updated_tag_ids = Vec::new();
    for tag_id in &processed.tags {
        sqlx::query(
            "INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2) \
             ON CONFLICT DO NOTHING",
        )
        .bind(status.id)
        .bind(tag_id)
        .execute(context.pool)
        .await?;

        let updated = sqlx::query(
            "UPDATE tags SET last_status_at = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 AND (last_status_at IS NULL \
               OR (last_status_at < $2 AND last_status_at < $3))",
        )
        .bind(tag_id)
        .bind(status.created_at)
        .bind((context.now - chrono::Duration::hours(12)).naive_utc())
        .execute(context.pool)
        .await?;
        if updated.rows_affected() > 0 {
            updated_tag_ids.push(*tag_id);
        }
    }

    crate::support::chewy::strategy::mastodon::update(
        context.redis,
        crate::config::chewy::enabled_from_process(),
        crate::app::chewy::Index::Tags,
        &updated_tag_ids,
    )
    .await?;

    crate::models::trends::tags::register(
        context.pool,
        context.redis,
        status,
        &crate::models::trends::statuses::author_facts(context.pool, status.account_id).await?,
        context.now,
    )
    .await?;

    if processed.tags.is_empty() || !status.is_distributable() {
        return Ok(());
    }

    for tag_id in &processed.tags {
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
    Ok(())
}

async fn attach_tagged_objects(
    context: &mut Context<'_>,
    status: &StatusRow,
    processed: &Processed,
) -> AppResult<()> {
    for (ap_type, object_id, uri) in &processed.tagged_objects {
        let _ = crate::models::tagged_object::TaggedObject::create(
            context.pool,
            crate::models::tagged_object::NewTaggedObject {
                ap_type: ap_type.clone(),
                object_id: *object_id,
                object_type: Some("Collection".to_owned()),
                status_id: status.id,
                uri: uri.clone(),
            },
        )
        .await;
    }
    Ok(())
}

async fn attach_mentions(
    context: &mut Context<'_>,
    status: &StatusRow,
    processed: &Processed,
) -> AppResult<()> {
    for (account_id, silent) in &processed.mentions {
        let _ =
            crate::models::mention::Mention::create(context.pool, *account_id, status.id, *silent)
                .await;
    }
    Ok(())
}

pub(crate) async fn attach_counts(
    context: &mut Context<'_>,
    status: &StatusRow,
    parser: &StatusParser<'_>,
) -> AppResult<()> {
    let likes = parser.favourites_count().and_then(Value::as_i64);
    let shares = parser.reblogs_count().and_then(Value::as_i64);
    if likes.is_none() && shares.is_none() {
        return Ok(());
    }

    sqlx::query(
        "INSERT INTO status_stats (status_id, replies_count, reblogs_count, favourites_count, \
         untrusted_reblogs_count, untrusted_favourites_count, created_at, updated_at) \
         VALUES ($1, 0, 0, 0, $2, $3, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (status_id) DO UPDATE SET \
           untrusted_reblogs_count = COALESCE(EXCLUDED.untrusted_reblogs_count, \
                                              status_stats.untrusted_reblogs_count), \
           untrusted_favourites_count = COALESCE(EXCLUDED.untrusted_favourites_count, \
                                                 status_stats.untrusted_favourites_count), \
           updated_at = (now() AT TIME ZONE 'UTC')",
    )
    .bind(status.id)
    .bind(shares)
    .bind(likes)
    .execute(context.pool)
    .await?;
    Ok(())
}

async fn process_attachments(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    object: &Value,
) -> AppResult<(
    Vec<crate::models::media_attachment::MediaAttachmentRow>,
    Vec<String>,
)> {
    let Some(attachments) = object.get("attachment").filter(|value| !value.is_null()) else {
        return Ok((Vec::new(), Vec::new()));
    };

    let skip = skip_download(context, account).await?;
    let mut created = Vec::new();
    let mut links = Vec::new();

    for attachment in crate::app::helpers::json_ld_helper::as_array(attachments) {
        if let Some(url) =
            crate::app::lib::activitypub_media_attachment_parser::link_url(&attachment)
        {
            links.push(url);
            continue;
        }
        if created.len() >= crate::models::status::MEDIA_ATTACHMENTS_LIMIT {
            break;
        }
        use crate::app::lib::activitypub_media_attachment_parser as media_parser;
        let Some(remote_url) = media_parser::remote_url(&attachment).filter(|url| !is_blank(url))
        else {
            continue;
        };
        let focus = media_parser::focus(&attachment).and_then(|value| {
            let items = value.as_array()?;
            Some((items.first()?.as_f64()?, items.get(1)?.as_f64()?))
        });

        let mut row = crate::models::media_attachment::MediaAttachmentRow::create_remote(
            context.pool,
            &crate::models::media_attachment::NewRemoteMediaAttachment {
                account_id: account.id,
                remote_url,
                thumbnail_remote_url: media_parser::thumbnail_remote_url(&attachment),
                description: media_parser::description(&attachment),
                focus,
                blurhash: media_parser::blurhash(&attachment)
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            },
        )
        .await?;

        let content_type = media_parser::file_content_type(&attachment);
        let unsupported = content_type
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|mime| {
                !crate::models::media_attachment::supported_mime_types().contains(&mime)
            });

        if !unsupported && !skip {
            let fetch = crate::models::concerns::remotable::Fetch {
                date: context.date,
                environment: context.environment,
                signer: None,
            };
            let downloaded = row
                .download_file(context.pool, storage, fetch, context.binaries)
                .await?;
            if downloaded.is_err() {
                workers::perform_in(
                    context.redis,
                    workers::redownload_media(),
                    (PROCESSING_DELAY_MIN
                        + crate::vendor::secure_random::random_below(
                            PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN,
                        )) as f64,
                    vec![serde_json::json!(row.id)],
                )
                .await?;
            } else {
                let fetch = crate::models::concerns::remotable::Fetch {
                    date: context.date,
                    environment: context.environment,
                    signer: None,
                };
                row.download_thumbnail(context.pool, storage, fetch, context.binaries)
                    .await?;
            }
        }

        created.push(row);
    }

    Ok((created, links))
}

async fn poll_vote(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<bool> {
    let Some(thread_id) = replied_to_status(context, activity, activity.object()).await? else {
        return Ok(false);
    };
    let thread = StatusRow::find(context.pool, thread_id).await?;
    let Some(poll_id) = thread.poll_id else {
        return Ok(false);
    };
    if !thread.is_local() {
        return Ok(false);
    }

    let poll = crate::models::poll::PollRow::find(context.pool, poll_id).await?;
    let Some(name) = activity.object().get("name").and_then(Value::as_str) else {
        return Ok(false);
    };
    let Some(choice) = poll.options.iter().position(|option| option == name) else {
        return Ok(false);
    };

    if crate::models::concerns::expireable::expired(
        poll.expires_at.map(|at| at.and_utc().timestamp() as f64),
        context.now.timestamp() as f64,
    ) {
        return Ok(true);
    }

    let mut locked_redis = context.redis.clone();
    let already_voted = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("vote:{poll_id}:{}", account.id),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || async {
            let already: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM poll_votes WHERE poll_id = $1 AND account_id = $2)",
            )
            .bind(poll_id)
            .bind(account.id)
            .fetch_one(context.pool)
            .await?;

            // `poll.votes.create!`: validated, and counted in the poll's tallies.
            crate::models::poll_vote::NewPollVote {
                account_id: account.id,
                choice: choice as i32,
                poll_id,
                uri: activity.object_uri().to_owned(),
            }
            .create(
                context.pool,
                &mut context.redis.clone(),
                context.now.naive_utc(),
            )
            .await?;

            Ok::<bool, AppError>(already)
        },
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?
    .transpose()?
    .unwrap_or(true);

    if !already_voted && poll.voters_count.is_some() {
        sqlx::query("UPDATE polls SET voters_count = voters_count + 1 WHERE id = $1")
            .bind(poll_id)
            .execute(context.pool)
            .await?;
    }

    if !poll.hide_totals {
        workers::perform_in(
            context.redis,
            workers::activitypub_distribute_poll_update(),
            3.0 * 60.0,
            vec![serde_json::json!(thread.id)],
        )
        .await?;
    }

    Ok(true)
}

async fn replied_to_status(
    context: &Context<'_>,
    activity: &Activity,
    object: &Value,
) -> AppResult<Option<i64>> {
    let uri = match crate::app::helpers::json_ld_helper::value_or_id(
        object.get("inReplyTo").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) if !is_blank(&uri) => uri,
        _ => return Ok(None),
    };

    let mut found = activity
        .status_from_uri(
            context.pool,
            Some(&uri),
            context.tag_manager,
            context.ostatus,
        )
        .await?;

    if found.is_none() {
        if let Some(atom_uri) = object.get("inReplyToAtomUri").and_then(Value::as_str) {
            if !is_blank(atom_uri) {
                found = activity
                    .status_from_uri(
                        context.pool,
                        Some(atom_uri),
                        context.tag_manager,
                        context.ostatus,
                    )
                    .await?;
            }
        }
    }

    Ok(found)
}

async fn conversation_from_uri(
    context: &mut Context<'_>,
    uri: Option<&str>,
) -> AppResult<Option<i64>> {
    let Some(uri) = uri else {
        return Ok(None);
    };

    if let Some(id) = context.ostatus.unique_tag_to_local_id(uri, "Conversation") {
        return Ok(crate::models::conversation::Conversation::find_by_id(
            context.pool,
            id.parse::<i64>().unwrap_or(0),
        )
        .await?
        .map(|conversation| conversation.id));
    }

    if crate::app::lib::activitypub_tag_manager::local_uri(Some(uri), context.tag_manager) {
        return Ok(crate::app::lib::activitypub_tag_manager::uri_to_resource(
            context.pool,
            Some(uri),
            crate::app::lib::activitypub_tag_manager::ResourceKind::Conversation,
            context.tag_manager,
            context.ostatus,
        )
        .await?
        .map(|resolved| resolved.id));
    }

    Ok(Some(
        crate::models::conversation::Conversation::find_or_create_by_uri(context.pool, uri)
            .await?
            .id,
    ))
}

async fn resolve_thread(
    context: &mut Context<'_>,
    activity: &Activity,
    status: &StatusRow,
    object: &Value,
) -> AppResult<()> {
    if !status.reply || status.in_reply_to_id.is_some() {
        return Ok(());
    }
    let uri = match crate::app::helpers::json_ld_helper::value_or_id(
        object.get("inReplyTo").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => uri,
        _ => return Ok(()),
    };
    if !crate::app::lib::request::is_valid_url(&uri) {
        return Ok(());
    }

    workers::perform_async(
        context.redis,
        workers::thread_resolve(),
        vec![
            serde_json::json!(status.id),
            serde_json::json!(uri),
            serde_json::json!({ "request_id": activity.options().request_id }),
        ],
    )
    .await?;
    Ok(())
}

async fn resolve_unresolved(
    context: &mut Context<'_>,
    activity: &Activity,
    status: &StatusRow,
    processed: &Processed,
) -> AppResult<()> {
    let request_id = serde_json::json!({ "request_id": activity.options().request_id });

    let mut seen: Vec<&String> = Vec::new();
    for uri in &processed.unresolved_mentions {
        if seen.contains(&uri) {
            continue;
        }
        seen.push(uri);
        workers::perform_in(
            context.redis,
            workers::mention_resolve(),
            (PROCESSING_DELAY_MIN
                + crate::vendor::secure_random::random_below(
                    PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN,
                )) as f64,
            vec![
                serde_json::json!(status.id),
                serde_json::json!(uri),
                request_id.clone(),
            ],
        )
        .await?;
    }

    let mut seen: Vec<&String> = Vec::new();
    for uri in &processed.unresolved_collections {
        if seen.contains(&uri) {
            continue;
        }
        seen.push(uri);
        workers::perform_in(
            context.redis,
            workers::tagged_collection_resolve(),
            (PROCESSING_DELAY_MIN
                + crate::vendor::secure_random::random_below(
                    PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN,
                )) as f64,
            vec![
                serde_json::json!(status.id),
                serde_json::json!(uri),
                request_id.clone(),
            ],
        )
        .await?;
    }

    Ok(())
}

async fn fetch_replies(
    context: &mut Context<'_>,
    activity: &Activity,
    status: &StatusRow,
    object: &Value,
) -> AppResult<()> {
    let Some(collection) = object.get("replies").filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let uri = match crate::app::helpers::json_ld_helper::value_or_id(collection) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    };
    let Some(uri) = uri else {
        return Ok(());
    };

    workers::perform_async(
        context.redis,
        workers::activitypub_fetch_replies(),
        vec![
            serde_json::json!(status.id),
            serde_json::json!(uri),
            serde_json::json!({ "request_id": activity.options().request_id }),
        ],
    )
    .await?;
    Ok(())
}

async fn distribute(
    context: &mut Context<'_>,
    activity: &Activity,
    status: &StatusRow,
    processed: &Processed,
    link: Option<&String>,
) -> AppResult<()> {
    workers::perform_in(
        context.redis,
        workers::link_crawl(),
        crate::vendor::secure_random::random_below(DISTRIBUTE_DELAY) as f64,
        vec![serde_json::json!(status.id), serde_json::json!(link)],
    )
    .await?;

    let within_window = status.decision().within_realtime_window(
        status.created_at.and_utc().timestamp(),
        context.now.timestamp(),
    );
    if activity.options().override_timestamps || within_window {
        workers::perform_async(
            context.redis,
            workers::distribution(),
            vec![
                serde_json::json!(status.id),
                serde_json::json!({ "silenced_account_ids": processed.silenced_account_ids }),
            ],
        )
        .await?;
    }
    Ok(())
}

async fn forward_for_reply(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
    status: &StatusRow,
    thread_id: Option<i64>,
) -> AppResult<()> {
    let Some(forwardable_json) = activity
        .options()
        .forwardable_json
        .as_ref()
        .filter(|json| crate::app::helpers::json_ld_helper::present(json))
    else {
        return Ok(());
    };
    if !status.is_distributable() {
        return Ok(());
    }
    let Some(thread_id) = thread_id else {
        return Ok(());
    };
    let thread = StatusRow::find(context.pool, thread_id).await?;
    let thread_author = crate::models::account::find(context.pool, thread.account_id).await?;
    if !thread_author.is_local() {
        return Ok(());
    }

    let body = crate::vendor::ruby_json::generate(&crate::vendor::ruby_json::node_from_value(
        forwardable_json,
    ))
    .map_err(|error| AppError::Internal(error.to_string()))?;
    workers::perform_async(
        context.redis,
        workers::activitypub_raw_distribution(),
        vec![
            serde_json::json!(body),
            serde_json::json!(thread.account_id),
            serde_json::json!([account.preferred_inbox_url()]),
        ],
    )
    .await?;
    Ok(())
}

async fn related_to_local_activity(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<bool> {
    if activity.should_fetch() {
        return Ok(true);
    }

    let options = parser_options(context, account);
    let parser = StatusParser::new(activity.json(), Some(activity.object()), &options);
    let visibility = parser.visibility();

    if matches!(visibility, Visibility::Public | Visibility::Unlisted) {
        if activity.followed_by_local_accounts(context.pool).await?
            || activity.requested_through_relay(context.pool).await?
        {
            return Ok(true);
        }
    } else if visibility == Visibility::Private
        && activity.followed_by_local_accounts(context.pool).await?
    {
        return Ok(true);
    }

    if matches!(visibility, Visibility::Public | Visibility::Unlisted) {
        if let Some(thread_id) = replied_to_status(context, activity, activity.object()).await? {
            let thread = StatusRow::find(context.pool, thread_id).await?;
            let author = crate::models::account::find(context.pool, thread.account_id).await?;
            if author.is_local() {
                return Ok(true);
            }
            let has_followers: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM follows WHERE target_account_id = $1)",
            )
            .bind(author.id)
            .fetch_one(context.pool)
            .await?;
            if has_followers {
                return Ok(true);
            }
        }
    }

    if activity.options().delivered_to_account_id.is_some() {
        return Ok(true);
    }

    let mut uris = audience(activity, activity.object(), "to");
    for uri in audience(activity, activity.object(), "cc") {
        if !uris.contains(&uri) {
            uris.push(uri);
        }
    }
    let borrowed: Vec<&str> = uris.iter().map(String::as_str).collect();
    Ok(
        !crate::app::lib::activitypub_tag_manager::uris_to_local_accounts(
            context.pool,
            &borrowed,
            context.tag_manager,
        )
        .await?
        .is_empty(),
    )
}

async fn skip_download(context: &Context<'_>, account: &AccountRow) -> AppResult<bool> {
    crate::models::domain_block::rejects_media_db(context.pool, account.domain.as_deref()).await
}
