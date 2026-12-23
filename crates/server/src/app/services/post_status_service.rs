use crate::vendor::ruby_string::is_blank;
use std::time::Duration;

use redis::AsyncCommands;
use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::{
    process_hashtags_service, process_links_service, process_mentions_service,
};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::{NewStatus, StatusRow, Visibility, MEDIA_ATTACHMENTS_LIMIT};

pub const EMAIL_DISTRIBUTION_DELAY: f64 = 5.0 * 60.0;

pub const EMAIL_DISTRIBUTION_TTL: i64 = 60 * 60;

const IDEMPOTENCY_TTL: i64 = 3_600;

const LOCK_AUTORELEASE: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PollOptions {
    pub options: Vec<String>,
    pub expires_in: Option<i64>,
    pub multiple: bool,
    pub hide_totals: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub text: Option<String>,
    pub thread_id: Option<i64>,
    pub quoted_status_id: Option<i64>,
    pub quote_approval_policy: Option<i32>,
    pub sensitive: Option<bool>,
    pub visibility: Option<String>,
    pub spoiler_text: Option<String>,
    pub language: Option<String>,
    pub scheduled_at: Option<chrono::DateTime<chrono::Utc>>,
    pub poll: Option<PollOptions>,
    pub media_ids: Option<Vec<String>>,
    pub application_id: Option<i64>,
    pub idempotency: Option<String>,
    pub with_rate_limit: bool,
    pub allowed_mentions: Option<Vec<i64>>,
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Status(Box<StatusRow>),
    Scheduled(Box<crate::models::scheduled_status::ScheduledStatus>),
    DroppedStatus(Box<DroppedStatus>),
    DroppedScheduled(Box<DroppedScheduled>),
}

#[derive(Debug, Clone)]
pub struct DroppedStatus {
    pub id: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub account_id: i64,
    pub text: String,
    pub spoiler_text: String,
    pub sensitive: bool,
    pub visibility: i32,
    pub language: Option<String>,
    pub in_reply_to_id: Option<i64>,
    pub in_reply_to_account_id: Option<i64>,
    pub quote_approval_policy: i32,
    pub quoted_status_id: Option<i64>,
    pub media_ids: Vec<i64>,
    pub mention_ids: Vec<i64>,
    pub application_id: Option<i64>,
    pub poll: Option<PollOptions>,
}

#[derive(Debug, Clone)]
pub struct DroppedScheduled {
    pub scheduled_at: Option<chrono::DateTime<chrono::Utc>>,
    pub params: Value,
    pub media_ids: Vec<i64>,
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<Outcome> {
    let prepared = preprocess_attributes(context, account, options).await?;
    let Some(key) = options
        .idempotency
        .as_deref()
        .filter(|value| !is_blank(value))
    else {
        return perform(
            verifier, context, storage, account, options, prepared, signer,
        )
        .await;
    };

    let lock_name = format!("idempotency:lock:status:{}:{key}", account.id);
    let cache_key = format!("idempotency:status:{}:{key}", account.id);
    let mut locked_redis = context.redis.clone();

    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &lock_name,
        LOCK_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || async {
            let duplicate: Option<i64> = context.redis.get(&cache_key).await?;
            if let Some(id) = duplicate {
                return if prepared.scheduled_at.is_some() {
                    Ok(Outcome::Scheduled(Box::new(
                        crate::models::scheduled_status::ScheduledStatus::find_for_account(
                            context.pool,
                            account.id,
                            id,
                        )
                        .await?,
                    )))
                } else {
                    Ok(Outcome::Status(Box::new(
                        StatusRow::find(context.pool, id).await?,
                    )))
                };
            }

            let outcome = perform(
                verifier, context, storage, account, options, prepared, signer,
            )
            .await?;
            if let Some(id) = outcome_id(&outcome) {
                let _: () = context
                    .redis
                    .set_ex(&cache_key, id, IDEMPOTENCY_TTL as u64)
                    .await?;
            }
            Ok::<_, AppError>(outcome)
        },
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    outcome.transpose()?.ok_or(AppError::TemporaryProblem)
}

fn outcome_id(outcome: &Outcome) -> Option<i64> {
    match outcome {
        Outcome::Status(status) => Some(status.id),
        Outcome::Scheduled(scheduled) => Some(scheduled.id),
        Outcome::DroppedStatus(_) | Outcome::DroppedScheduled(_) => None,
    }
}

struct Prepared {
    text: String,
    sensitive: bool,
    visibility: i32,
    spoiler_text: String,
    language: Option<String>,
    scheduled_at: Option<chrono::DateTime<chrono::Utc>>,
    media: Vec<MediaAttachmentRow>,
    ordered_media_attachment_ids: Vec<i64>,
}

async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    options: &Options,
    mut prepared: Prepared,
    signer: Option<Signer<'_>>,
) -> AppResult<Outcome> {
    let media = validate_media(context, account, options).await?;
    for id in requested_media_ids(options) {
        if media.iter().any(|attachment| attachment.id == id)
            && !prepared.ordered_media_attachment_ids.contains(&id)
        {
            prepared.ordered_media_attachment_ids.push(id);
        }
    }
    prepared.media = media;

    if prepared.scheduled_at.is_some() {
        return schedule_status(context, account, options, &prepared).await;
    }

    let outcome = process_status(
        verifier, context, storage, account, options, prepared, signer,
    )
    .await?;

    if let Outcome::Status(status) = &outcome {
        postprocess_status(context, account, status).await?;
        bump_potential_friendship(context, account, status).await?;
    }

    Ok(outcome)
}

async fn preprocess_attributes(
    context: &Context<'_>,
    account: &AccountRow,
    options: &Options,
) -> AppResult<Prepared> {
    let settings = user_settings(context, account.id).await?;

    let spoiler_text = options.spoiler_text.clone().unwrap_or_default();
    let spoiler_present = !is_blank(&spoiler_text);

    let sensitive = match options.sensitive {
        Some(value) => value,
        None => settings
            .as_ref()
            .is_some_and(|settings| settings.setting_default_sensitive()),
    } || spoiler_present;

    let mut text = options.text.clone().unwrap_or_default();
    let mut spoiler_text = spoiler_text;
    if is_blank(&text) && spoiler_present && options.quoted_status_id.is_none() {
        text = std::mem::take(&mut spoiler_text);
    }

    let requested = options
        .visibility
        .clone()
        .or_else(|| settings.as_ref().map(|s| s.setting_default_privacy()));
    let mut visibility = match &requested {
        None => None,
        Some(name) => Some(
            Visibility::from_name(name)
                .ok_or_else(|| AppError::Validation("Visibility is invalid".to_owned()))?,
        ),
    };

    if visibility == Some(Visibility::Public) && account.silenced_at.is_some() {
        visibility = Some(Visibility::Unlisted);
    }

    if let Some(quoted_status_id) = options.quoted_status_id {
        let quoted = StatusRow::find(context.pool, quoted_status_id).await?;
        if Visibility::from_i32(quoted.visibility) == Some(Visibility::Private)
            && matches!(visibility, Some(Visibility::Public | Visibility::Unlisted))
        {
            visibility = Some(Visibility::Private);
        }
    }

    let visibility = visibility.unwrap_or(if account.locked {
        Visibility::Private
    } else {
        Visibility::Public
    });

    let scheduled_at = options.scheduled_at.filter(|at| *at > context.now);

    let language = crate::app::helpers::languages_helper::valid_locale_cascade([
        options.language.as_deref(),
        settings
            .as_ref()
            .and_then(|settings| settings.preferred_posting_language())
            .as_deref(),
        Some(crate::config::i18n::default_locale(
            crate::config::env::process(),
        )),
    ]);

    Ok(Prepared {
        text,
        sensitive,
        visibility: visibility.as_i32(),
        spoiler_text,
        language,
        scheduled_at,
        media: Vec::new(),
        ordered_media_attachment_ids: Vec::new(),
    })
}

fn requested_media_ids(options: &Options) -> Vec<i64> {
    options
        .media_ids
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|id| crate::vendor::ruby_coerce::to_i(id))
        .collect()
}

pub(crate) async fn user_settings(
    context: &Context<'_>,
    account_id: i64,
) -> AppResult<Option<crate::models::concerns::user::has_settings::HasSettings>> {
    let user_id: Option<i64> =
        crate::models::user::id_for_account(context.pool, account_id).await?;

    let Some(user_id) = user_id else {
        return Ok(None);
    };

    crate::models::concerns::user::has_settings::HasSettings::load(
        context.pool,
        user_id,
        &crate::models::user::mailer_locale(),
    )
    .await
    .map(Some)
    .map_err(|error| AppError::Internal(error.to_string()))
}

async fn validate_media(
    context: &Context<'_>,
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
         WHERE account_id = $1 AND status_id IS NULL AND id = ANY($2) ORDER BY id ASC",
        crate::models::media_attachment::COLUMNS
    )))
    .bind(account.id)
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

async fn process_status<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    options: &Options,
    mut prepared: Prepared,
    signer: Option<Signer<'_>>,
) -> AppResult<Outcome> {
    let mentions = process_mentions_service::call(
        context,
        storage,
        &mut process_mentions_service::Draft {
            id: None,
            account_id: account.id,
            local: account.is_local(),
            text: &mut prepared.text,
        },
    )
    .await?;

    safeguard_mentions(options, &mentions)?;
    safeguard_private_mention_quote(context, account, options, &prepared, &mentions).await?;

    let tagged = process_links_service::call(
        verifier,
        context,
        storage,
        &process_links_service::Draft {
            id: None,
            local: account.is_local(),
            text: &prepared.text,
        },
        signer,
    )
    .await?;

    if let Err(error) = preflight(context, account, options, &prepared, &mentions).await {
        return match error {
            crate::app::lib::antispam::Error::SilentlyDrop(dummy) => {
                let dropped = dummy.status();
                Ok(Outcome::DroppedStatus(Box::new(DroppedStatus {
                    id: dropped.id.unwrap_or_default(),
                    created_at: dropped.created_at.unwrap_or(context.now),
                    account_id: account.id,
                    text: prepared.text,
                    spoiler_text: prepared.spoiler_text,
                    sensitive: prepared.sensitive,
                    visibility: prepared.visibility,
                    language: prepared.language,
                    in_reply_to_id: options.thread_id,
                    in_reply_to_account_id: dropped.in_reply_to_account_id,
                    quote_approval_policy: options.quote_approval_policy.unwrap_or(0),
                    quoted_status_id: options.quoted_status_id,
                    media_ids: prepared.media.iter().map(|media| media.id).collect(),
                    mention_ids: dummy
                        .active_mentions()
                        .iter()
                        .map(|mention| mention.account_id)
                        .collect(),
                    application_id: options.application_id,
                    poll: options.poll.clone(),
                })))
            }
            crate::app::lib::antispam::Error::App(error) => Err(error),
        };
    }

    let status = StatusRow::create(
        context.pool,
        context.redis,
        NewStatus {
            account_id: account.id,
            text: prepared.text.clone(),
            spoiler_text: prepared.spoiler_text.clone(),
            visibility: prepared.visibility,
            sensitive: prepared.sensitive,
            language: prepared.language.clone(),
            in_reply_to_id: options.thread_id,
            reblog_of_id: None,
            uri: None,
            url: None,
            application_id: options.application_id,
            poll_id: None,
            ordered_media_attachment_ids: Some(prepared.ordered_media_attachment_ids.clone()),
            with_quote: options.quoted_status_id.is_some(),
            quote_approval_policy: options.quote_approval_policy.unwrap_or(0),
            created_at: None,
            override_timestamps: false,
            rate_limit: options.with_rate_limit,
        },
    )
    .await?;

    for mention in &mentions {
        crate::models::mention::Mention::create(
            context.pool,
            mention.account_id,
            status.id,
            mention.silent,
        )
        .await?;
    }

    for collection in &tagged {
        crate::models::tagged_object::TaggedObject::upsert_collection(
            context.pool,
            status.id,
            collection.collection_id,
            collection.uri.as_deref(),
        )
        .await?;
    }

    for attachment in &prepared.media {
        sqlx::query(
            "UPDATE media_attachments SET status_id = $2, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(attachment.id)
        .bind(status.id)
        .execute(context.pool)
        .await?;
    }

    let status = attach_poll(context, account, options, status).await?;
    attach_quote(context, account, options, &status).await?;
    status.trigger_create_webhooks(context.redis).await?;

    Ok(Outcome::Status(Box::new(status)))
}

async fn attach_poll(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
    status: StatusRow,
) -> AppResult<StatusRow> {
    let Some(poll) = &options.poll else {
        return Ok(status);
    };

    let expires_at = poll
        .expires_in
        .map(|seconds| (context.now + chrono::Duration::seconds(seconds)).naive_utc());

    let created = crate::models::poll::PollRow::create(
        context.pool,
        crate::models::poll::NewPoll {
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
    .await?;

    sqlx::query("UPDATE statuses SET poll_id = $2 WHERE id = $1")
        .bind(status.id)
        .bind(created.id)
        .execute(context.pool)
        .await?;

    StatusRow::find(context.pool, status.id).await
}

async fn attach_quote(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
    status: &StatusRow,
) -> AppResult<()> {
    let Some(quoted_status_id) = options.quoted_status_id else {
        return Ok(());
    };

    let quoted = StatusRow::find(context.pool, quoted_status_id).await?;
    // `Quote#set_activity_uri`: the id of the QuoteRequest the quoted account will answer.
    let activity_uri = (!quoted.is_local()).then(|| {
        let account_uri = context
            .uris
            .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(account),
            ))
            .unwrap_or_else(|| account.uri.clone());
        crate::models::quote::activity_uri_for(&account_uri, &crate::vendor::secure_random::uuid())
    });

    sqlx::query(
        "INSERT INTO quotes (account_id, status_id, quoted_status_id, quoted_account_id, \
         activity_uri, legacy, state, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, FALSE, $6, (now() AT TIME ZONE 'UTC'), \
                 (now() AT TIME ZONE 'UTC'))",
    )
    .bind(account.id)
    .bind(status.id)
    .bind(quoted.id)
    .bind(quoted.account_id)
    .bind(activity_uri)
    .bind(crate::models::quote::State::Pending.value())
    .execute(context.pool)
    .await?;

    let Some(mut quote) =
        crate::models::quote::Quote::find_by_status(context.pool, status.id).await?
    else {
        return Ok(());
    };

    quote.ensure_quoted_access(context.pool).await?;

    if quoted.is_local() {
        let facts = crate::policies::status_policy::StatusPolicyFacts::load(
            context.pool,
            quoted.id,
            Some(account.id),
        )
        .await?;
        let quote_policy = quoted
            .decision()
            .quote_policy_for_account_db(context.pool, Some(account.id))
            .await?;
        if facts.quote(quote_policy) {
            quote.accept(context.pool, context.redis, None).await?;
        }
    }

    Ok(())
}

fn safeguard_mentions(
    options: &Options,
    mentions: &[process_mentions_service::ResolvedMention],
) -> AppResult<()> {
    let Some(allowed) = options.allowed_mentions.as_deref() else {
        return Ok(());
    };

    let unexpected: Vec<i64> = mentions
        .iter()
        .map(|mention| mention.account_id)
        .filter(|id| !allowed.contains(id))
        .collect();

    if unexpected.is_empty() {
        Ok(())
    } else {
        Err(AppError::UnexpectedMentions(unexpected))
    }
}

async fn safeguard_private_mention_quote(
    context: &Context<'_>,
    account: &AccountRow,
    options: &Options,
    prepared: &Prepared,
    mentions: &[process_mentions_service::ResolvedMention],
) -> AppResult<()> {
    let Some(quoted_status_id) = options.quoted_status_id else {
        return Ok(());
    };
    if Visibility::from_i32(prepared.visibility) != Some(Visibility::Direct) {
        return Ok(());
    }

    let quoted = StatusRow::find(context.pool, quoted_status_id).await?;
    if quoted.account_id == account.id
        || mentions
            .iter()
            .any(|mention| mention.account_id == quoted.account_id && !mention.silent)
    {
        return Ok(());
    }

    Err(AppError::Validation(
        "Cannot quote a non-mentioned user in a Private Mention post.".to_owned(),
    ))
}

async fn preflight(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
    prepared: &Prepared,
    mentions: &[process_mentions_service::ResolvedMention],
) -> Result<(), crate::app::lib::antispam::Error> {
    let thread = match options.thread_id {
        None => None,
        Some(thread_id) => {
            let parent = StatusRow::find(context.pool, thread_id).await?;
            Some(crate::app::lib::antispam::ThreadRef {
                account_id: parent.account_id,
                is_reply: parent.reply,
                in_reply_to_account_id: parent.in_reply_to_account_id,
                reblog: None,
            })
        }
    };

    let preflight_status = crate::app::lib::antispam::PreflightStatus {
        text: prepared.text.clone(),
        account_id: account.id,
        account_created_at: Some(account.created_at.and_utc()),
        thread,
        mentions: mentions
            .iter()
            .map(|mention| crate::app::lib::antispam::Mention {
                account_id: mention.account_id,
                silent: mention.silent,
            })
            .collect(),
        id: None,
        created_at: None,
        in_reply_to_account_id: None,
        destroyed: false,
    };

    let routes = context.routes.clone();
    crate::app::lib::antispam::Antispam::new(preflight_status)
        .local_preflight_check(context.pool, context.redis, &routes, context.now)
        .await
}

async fn schedule_status(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
    prepared: &Prepared,
) -> AppResult<Outcome> {
    safeguard_private_mention_quote(context, account, options, prepared, &[]).await?;

    if let Err(error) = preflight(context, account, options, prepared, &[]).await {
        return match error {
            crate::app::lib::antispam::Error::SilentlyDrop(_) => {
                Ok(Outcome::DroppedScheduled(Box::new(DroppedScheduled {
                    scheduled_at: prepared.scheduled_at,
                    params: scheduled_options(options, prepared),
                    media_ids: prepared.media.iter().map(|media| media.id).collect(),
                })))
            }
            crate::app::lib::antispam::Error::App(error) => Err(error),
        };
    }

    let scheduled = crate::models::scheduled_status::ScheduledStatus::create(
        context.pool,
        account.id,
        prepared.scheduled_at.map(|at| at.naive_utc()),
        Some(&scheduled_options(options, prepared)),
    )
    .await?;

    for attachment in &prepared.media {
        sqlx::query(
            "UPDATE media_attachments SET scheduled_status_id = $2, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(attachment.id)
        .bind(scheduled.id)
        .execute(context.pool)
        .await?;
    }

    Ok(Outcome::Scheduled(Box::new(scheduled)))
}

fn scheduled_options(options: &Options, prepared: &Prepared) -> Value {
    let mut params = serde_json::Map::new();
    params.insert(
        "text".to_owned(),
        Value::String(options.text.clone().unwrap_or_default()),
    );
    params.insert(
        "in_reply_to_id".to_owned(),
        options
            .thread_id
            .map_or(Value::Null, |id| Value::from(id.to_string())),
    );
    params.insert(
        "quoted_status_id".to_owned(),
        options
            .quoted_status_id
            .map_or(Value::Null, |id| Value::from(id.to_string())),
    );
    params.insert(
        "application_id".to_owned(),
        options.application_id.map_or(Value::Null, Value::from),
    );
    params.insert("scheduled_at".to_owned(), Value::Null);
    params.insert("idempotency".to_owned(), Value::Null);
    params.insert("with_rate_limit".to_owned(), Value::Bool(false));
    params.insert("sensitive".to_owned(), Value::Bool(prepared.sensitive));
    params.insert(
        "spoiler_text".to_owned(),
        Value::String(prepared.spoiler_text.clone()),
    );
    params.insert(
        "visibility".to_owned(),
        Visibility::from_i32(prepared.visibility).map_or(Value::Null, |visibility| {
            Value::String(visibility.name().to_owned())
        }),
    );
    params.insert(
        "language".to_owned(),
        prepared.language.clone().map_or(Value::Null, Value::String),
    );
    params.insert(
        "media_ids".to_owned(),
        Value::Array(
            options
                .media_ids
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(Value::String)
                .collect(),
        ),
    );
    if let Some(policy) = options.quote_approval_policy {
        params.insert("quote_approval_policy".to_owned(), Value::from(policy));
    }
    if let Some(poll) = &options.poll {
        params.insert(
            "poll".to_owned(),
            serde_json::json!({
                "options": poll.options,
                "expires_in": poll.expires_in,
                "multiple": poll.multiple,
                "hide_totals": poll.hide_totals,
            }),
        );
    }
    Value::Object(params)
}

async fn postprocess_status(
    context: &mut Context<'_>,
    account: &AccountRow,
    status: &StatusRow,
) -> AppResult<()> {
    process_hashtags_service::call(context.pool, context.redis, status, &[]).await?;

    let author =
        crate::models::trends::statuses::author_facts(context.pool, status.account_id).await?;
    crate::models::trends::tags::register(
        context.pool,
        context.redis,
        status,
        &author,
        context.now,
    )
    .await?;

    workers::perform_async(
        context.redis,
        workers::link_crawl(),
        vec![serde_json::json!(status.id)],
    )
    .await?;
    workers::perform_async(
        context.redis,
        workers::distribution(),
        vec![serde_json::json!(status.id)],
    )
    .await?;

    process_email_subscriptions(context, account, status).await?;

    workers::perform_async(
        context.redis,
        workers::activitypub_distribution(),
        vec![serde_json::json!(status.id)],
    )
    .await?;

    if let Some(poll_id) = status.poll_id {
        let poll = crate::models::poll::PollRow::find(context.pool, poll_id).await?;
        if let Some(expires_at) = poll.expires_at {
            workers::perform_in(
                context.redis,
                workers::poll_expiration_notify(),
                expires_at.and_utc().timestamp() as f64,
                vec![serde_json::json!(poll.id)],
            )
            .await?;
        }
    }

    if let Some(quote) =
        crate::models::quote::Quote::find_by_status(context.pool, status.id).await?
    {
        if let Some(quoted_status_id) = quote.quoted_status_id {
            let quoted = StatusRow::find(context.pool, quoted_status_id).await?;
            if !quoted.is_local() {
                workers::perform_async(
                    context.redis,
                    workers::activitypub_quote_request(),
                    vec![serde_json::json!(quote.id)],
                )
                .await?;
            }
        }
    }

    Ok(())
}

fn settings() -> &'static crate::app::services::activitypub_context::Settings {
    static SETTINGS: std::sync::LazyLock<crate::app::services::activitypub_context::Settings> =
        std::sync::LazyLock::new(|| {
            let env = crate::config::env::process();
            crate::app::services::activitypub_context::Settings::resolve(
                env,
                crate::config::RailsEnv::from_env(env),
            )
        });
    &SETTINGS
}

async fn process_email_subscriptions(
    context: &mut Context<'_>,
    account: &AccountRow,
    status: &StatusRow,
) -> AppResult<()> {
    if !crate::config::email_subscriptions::enabled_from_process() {
        return Ok(());
    }

    let enabled = settings()
        .read(context.pool, context.redis, "email_subscriptions")
        .await?;
    if enabled != crate::vendor::psych::Value::Bool(true) {
        return Ok(());
    }

    if Visibility::from_i32(status.visibility) != Some(Visibility::Public) {
        return Ok(());
    }
    if status.reply && status.in_reply_to_account_id != Some(status.account_id) {
        return Ok(());
    }

    let Some(settings) = user_settings(context, account.id).await? else {
        return Ok(());
    };
    if !settings.email_subscriptions_enabled() {
        return Ok(());
    }

    let user_ids = crate::models::user::PersistedUser::those_who_can(
        context.pool,
        &[crate::models::user_role::Privilege::ManageEmailSubscriptions],
    )
    .await?;
    let permitted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE account_id = $1 AND id = ANY($2))",
    )
    .bind(account.id)
    .bind(&user_ids)
    .fetch_one(context.pool)
    .await?;
    if !permitted {
        return Ok(());
    }

    let key = format!("email_subscriptions:{}:next_batch", status.account_id);
    let _: () = context.redis.sadd(&key, status.id).await?;
    let _: () = context.redis.expire(&key, EMAIL_DISTRIBUTION_TTL).await?;

    workers::perform_in(
        context.redis,
        workers::email_distribution(),
        EMAIL_DISTRIBUTION_DELAY,
        vec![serde_json::json!(status.account_id)],
    )
    .await?;

    Ok(())
}

async fn bump_potential_friendship(
    context: &mut Context<'_>,
    account: &AccountRow,
    status: &StatusRow,
) -> AppResult<()> {
    if !status.reply || status.in_reply_to_account_id == Some(account.id) {
        return Ok(());
    }

    crate::app::lib::activity_tracker::increment(context.redis, "activity:interactions").await?;
    Ok(())
}
