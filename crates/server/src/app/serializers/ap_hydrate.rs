use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::activitypub_tag_manager::{ConversationRef, LoadedStatusAudience, QuoteRef};
use crate::app::lib::inline_renderer::{account_ref, status_ref, Renderer};
use crate::app::serializers::ap_serializer as ap;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::StatusRow;

pub struct PayloadContext<'a> {
    pub loader: &'a dyn crate::vendor::json_ld::context::DocumentLoader,
    pub authorized_fetch_mode: bool,
    pub created: &'a str,
}

pub async fn sign(
    pool: &PgPool,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    doc: &ap::Doc,
    signer_account: &AccountRow,
    record_signs: bool,
    sign_with: Option<&serde_json::Value>,
) -> AppResult<String> {
    let creator = signing_creator(pool, renderer, signer_account, sign_with).await?;
    serialize_signed(context, doc, record_signs, &creator, false).await
}

pub async fn sign_always(
    pool: &PgPool,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    doc: &ap::Doc,
    signer_account: &AccountRow,
    record_signs: bool,
) -> AppResult<String> {
    let creator = signing_creator(pool, renderer, signer_account, None).await?;
    serialize_signed(context, doc, record_signs, &creator, true).await
}

async fn signing_creator(
    pool: &PgPool,
    renderer: &Renderer,
    signer_account: &AccountRow,
    sign_with: Option<&serde_json::Value>,
) -> AppResult<crate::app::lib::activitypub::linked_data_signature::SigningCreator> {
    let reference = account_ref(signer_account);
    let account_uri = renderer
        .ctx
        .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            reference.clone(),
        ))
        .unwrap_or_else(|| signer_account.uri.clone());
    let explicit = sign_with.and_then(|value| match value {
        serde_json::Value::String(private_key) => Some(
            crate::app::lib::activitypub::linked_data_signature::SigningCreator {
                key_uri: format!("{account_uri}#main-key"),
                public_key: String::new(),
                private_key: Some(private_key.clone()),
            },
        ),
        serde_json::Value::Object(keypair) => {
            let private_key = keypair.get("private_key")?.as_str()?.to_owned();
            let key_uri = keypair
                .get("local_fragment")
                .and_then(serde_json::Value::as_str)
                .map(|fragment| format!("{account_uri}{fragment}"))
                .or_else(|| {
                    keypair
                        .get("uri")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                })?;
            Some(
                crate::app::lib::activitypub::linked_data_signature::SigningCreator {
                    key_uri,
                    public_key: keypair
                        .get("public_key")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    private_key: Some(private_key),
                },
            )
        }
        _ => None,
    });
    let creator = if let Some(explicit) = explicit {
        explicit
    } else if let Some(keypair) = crate::models::keypair::local_signing_key(
        pool,
        signer_account.id,
        chrono::Utc::now().naive_utc(),
    )
    .await?
    {
        let environment = crate::config::env::process();
        let encryption = crate::vendor::active_record_encryption::Config::from_env(environment);
        let private_key = match encryption.as_ref() {
            Some(encryption) => keypair
                .private_key(encryption)
                .map_err(|error| AppError::Internal(format!("{error:?}")))?,
            None => keypair.encrypted_private_key.clone(),
        };
        crate::app::lib::activitypub::linked_data_signature::SigningCreator {
            key_uri: keypair.full_uri(&account_uri),
            public_key: keypair.public_key,
            private_key,
        }
    } else {
        crate::app::lib::activitypub::linked_data_signature::SigningCreator {
            key_uri: renderer.ctx.uris.key_uri_for(
                &crate::app::lib::activitypub_tag_manager::Target::Account(reference),
            ),
            public_key: signer_account.public_key.clone(),
            private_key: signer_account.private_key.clone(),
        }
    };
    Ok(creator)
}

async fn serialize_signed(
    context: &PayloadContext<'_>,
    doc: &ap::Doc,
    record_signs: bool,
    creator: &crate::app::lib::activitypub::linked_data_signature::SigningCreator,
    always_sign: bool,
) -> AppResult<String> {
    let value = crate::app::services::payloadable::serialize_payload(
        doc,
        record_signs,
        &crate::app::services::payloadable::SignOptions {
            signer: Some(creator),
            sign_with: None,
            always_sign,
        },
        context.authorized_fetch_mode,
        context.created,
        context.loader,
    )
    .await
    .map_err(|error| AppError::Internal(format!("{error:?}")))?;
    Ok(serde_json::to_string(&value)?)
}

pub fn relation_payload(
    context: &ap::Ctx,
    account: &AccountRow,
    target: &AccountRow,
    id: i64,
    uri: Option<String>,
    serializer: fn(&ap::Ctx, &ap::Relation) -> ap::Doc,
) -> String {
    let relation = ap::Relation {
        uri,
        id,
        account: account_ref(account),
        target_account: account_ref(target),
    };
    crate::vendor::active_support_json::encode(&ap::render(&serializer(context, &relation)))
}

pub async fn note(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<ap::Note> {
    let author = account::find(pool, row.account_id).await?;
    let conversation = conversation_ref(pool, row.conversation_id).await?;
    let decision = row.decision();

    let thread = match row.in_reply_to_id {
        Some(parent_id) => match StatusRow::find_by_id(pool, parent_id).await? {
            Some(parent) => {
                let parent_author = account::find(pool, parent.account_id).await?;
                Some(ap::Thread {
                    status: status_ref(&parent, &parent_author, None),
                    created_at_date: date_of(parent.created_at),
                })
            }
            None => None,
        },
        None => None,
    };

    let poll = match row.poll_id {
        Some(poll_id) => poll(pool, poll_id, now).await?,
        None => None,
    };

    let stats: Option<(i64, i64)> = sqlx::query_as(
        "SELECT favourites_count, reblogs_count FROM status_stats WHERE status_id = $1",
    )
    .bind(row.id)
    .fetch_optional(pool)
    .await?;
    let (favourites_count, reblogs_count) = stats.unwrap_or((0, 0));

    Ok(ap::Note {
        status: status_ref(row, &author, conversation.clone()),
        created_at: row.created_at.and_utc().timestamp(),
        created_at_date: date_of(row.created_at),
        poll,
        spoiler_text: Some(row.spoiler_text.clone()),
        is_reply: decision.is_reply(),
        thread,
        audience: audience(pool, row.id).await?,
        account_sensitized: author.sensitized_at.is_some(),
        sensitive: row.sensitive,
        conversation: conversation_facts(pool, row.conversation_id, conversation).await?,
        content: crate::app::lib::inline_renderer::format_status_content(
            pool, redis, renderer, row,
        )
        .await?,
        language: row.language.clone(),
        edited: row.edited_at.is_some(),
        edited_at: row.edited_at.map(|at| at.and_utc().timestamp()),
        media_attachments: media_attachments(pool, renderer, row).await?,
        preview_links: preview_links(pool, row.id).await?,
        tags: tags(pool, redis, renderer, row, &author).await?,
        self_replies: self_replies(pool, row).await?,
        favourites_count,
        reblogs_count,
        quote: quote(pool, row.id).await?,
        interaction_policy: interaction_policy(row),
    })
}

pub async fn status_activity(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    inline_note: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<ap::StatusActivity> {
    let author = account::find(pool, row.account_id).await?;
    let conversation = conversation_ref(pool, row.conversation_id).await?;

    let note_doc = if inline_note {
        Some(ap::note(
            &renderer.ctx,
            &note(pool, redis, renderer, row, now).await?,
        ))
    } else {
        None
    };

    Ok(ap::StatusActivity {
        status: status_ref(row, &author, conversation),
        created_at: row.created_at.and_utc().timestamp(),
        audience: audience(pool, row.id).await?,
        note: note_doc,
    })
}

pub async fn create_note(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<ap::Doc> {
    let activity = status_activity(pool, redis, renderer, row, true, now).await?;
    Ok(ap::create_note(&renderer.ctx, &activity))
}

pub async fn update_note(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    updated_at: Option<chrono::NaiveDateTime>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<ap::Doc> {
    let activity = status_activity(pool, redis, renderer, row, true, now).await?;
    let edited_at = match updated_at {
        Some(at) => ap::EditedAt::DateTime(at.and_utc().timestamp()),
        None => ap::EditedAt::Time(
            row.edited_at
                .unwrap_or(row.created_at)
                .and_utc()
                .timestamp(),
        ),
    };
    Ok(ap::update_note(
        &renderer.ctx,
        &ap::UpdateNote {
            activity,
            edited_at,
        },
    ))
}

pub async fn announce_note(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<ap::Doc> {
    let reblog_of_id = row.reblog_of_id.ok_or(AppError::NotFound)?;
    let proper = StatusRow::find(pool, reblog_of_id).await?;
    let proper_author = account::find(pool, proper.account_id).await?;
    let proper_conversation = conversation_ref(pool, proper.conversation_id).await?;

    let activity = status_activity(pool, redis, renderer, row, false, now).await?;
    let boosted_own_status = proper.account_id == row.account_id;
    let proper_is_private = proper
        .decision()
        .visibility
        .is_some_and(|visibility| !visibility.is_distributable());

    let inlines = boosted_own_status && proper_is_private && proper.decision().is_local();
    let mut activity = activity;
    if inlines {
        activity.note = Some(ap::note(
            &renderer.ctx,
            &note(pool, redis, renderer, &proper, now).await?,
        ));
    }

    Ok(ap::announce_note(
        &renderer.ctx,
        &ap::Announce {
            activity,
            allow_inlining: true,
            boosted_own_status,
            proper_is_private,
            is_local: proper.decision().is_local(),
            proper: status_ref(&proper, &proper_author, proper_conversation),
        },
    ))
}

pub async fn update_poll(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<ap::Doc> {
    let author = account::find(pool, row.account_id).await?;
    let conversation = conversation_ref(pool, row.conversation_id).await?;
    let note_doc = ap::note(&renderer.ctx, &note(pool, redis, renderer, row, now).await?);

    let poll_updated_at: Option<chrono::NaiveDateTime> = match row.poll_id {
        Some(poll_id) => {
            sqlx::query_scalar("SELECT updated_at FROM polls WHERE id = $1")
                .bind(poll_id)
                .fetch_optional(pool)
                .await?
        }
        None => None,
    };

    Ok(ap::update_poll(
        &renderer.ctx,
        &ap::UpdatePoll {
            status: status_ref(row, &author, conversation),
            poll_updated_at: poll_updated_at
                .unwrap_or(row.updated_at)
                .and_utc()
                .timestamp(),
            audience: audience(pool, row.id).await?,
            object: note_doc,
        },
    ))
}

async fn audience(pool: &PgPool, status_id: i64) -> AppResult<ap::Audience> {
    let facts = LoadedStatusAudience::load(pool, status_id).await?;
    let mut ids: Vec<i64> = Vec::new();
    ids.push(facts.account_id);
    if let Some(reblog_account_id) = facts.reblog_account_id {
        ids.push(reblog_account_id);
    }
    for account in facts
        .mentions
        .iter()
        .chain(facts.silenced_followers.iter())
        .chain(facts.follow_requesters.iter())
    {
        ids.push(account.id);
    }
    ids.sort_unstable();
    ids.dedup();

    let accounts = account::find_by_ids(pool, &ids)
        .await?
        .iter()
        .map(account_ref)
        .collect();

    Ok(ap::Audience { facts, accounts })
}

async fn conversation_ref(
    pool: &PgPool,
    conversation_id: Option<i64>,
) -> AppResult<Option<ConversationRef>> {
    let Some(conversation_id) = conversation_id else {
        return Ok(None);
    };
    let row: Option<(Option<i64>, Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT parent_account_id, parent_status_id, uri FROM conversations WHERE id = $1",
    )
    .bind(conversation_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(parent_account_id, parent_status_id, uri)| ConversationRef {
            parent_account_id,
            parent_status_id,
            uri,
        },
    ))
}

async fn conversation_facts(
    pool: &PgPool,
    conversation_id: Option<i64>,
    reference: Option<ConversationRef>,
) -> AppResult<Option<ap::Conversation>> {
    let (Some(conversation_id), Some(reference)) = (conversation_id, reference) else {
        return Ok(None);
    };
    let created_at: Option<chrono::NaiveDateTime> =
        sqlx::query_scalar("SELECT created_at FROM conversations WHERE id = $1")
            .bind(conversation_id)
            .fetch_optional(pool)
            .await?;
    let Some(created_at) = created_at else {
        return Ok(None);
    };
    Ok(Some(ap::Conversation {
        id: conversation_id,
        created_at_date: date_of(created_at),
        reference,
    }))
}

async fn poll(
    pool: &PgPool,
    poll_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Option<ap::Poll>> {
    let Some(row) = crate::models::poll::PollRow::find_optional(pool, poll_id).await? else {
        return Ok(None);
    };
    let author = account::find(pool, row.account_id).await?;
    let facts = row.decision(!author.is_local());
    let epoch = now.timestamp() as f64;

    Ok(Some(ap::Poll {
        multiple: row.multiple,
        expires_at: row.expires_at.map(|at| at.and_utc().timestamp()),
        expired: facts.expired(epoch),
        voters_count: row.voters_count,
        options: facts
            .loaded_options(epoch)
            .into_iter()
            .map(|option| ap::PollOption {
                title: Some(option.title),
                votes_count: option.votes_count,
            })
            .collect(),
    }))
}

async fn media_attachments(
    pool: &PgPool,
    renderer: &Renderer,
    row: &StatusRow,
) -> AppResult<Vec<ap::MediaAttachment>> {
    let mut ordered = MediaAttachmentRow::for_status(pool, row.id).await?;
    if let Some(order) = &row.ordered_media_attachment_ids {
        ordered = order
            .iter()
            .filter_map(|wanted| {
                ordered
                    .iter()
                    .find(|attachment| attachment.id == *wanted)
                    .cloned()
            })
            .collect();
    }

    Ok(ordered
        .iter()
        .map(|attachment| {
            let facts = attachment.facts(&renderer.paperclip, false);
            ap::MediaAttachment {
                local: facts.local,
                asset_url: facts.file_url_original.clone(),
                remote_url: facts.remote_url.clone(),
                description: facts.description.clone(),
                file_content_type: attachment.file_content_type.clone().unwrap_or_default(),
                blurhash: facts.blurhash.clone(),
                meta: attachment.file_meta.clone(),
                thumbnail: facts.thumbnail_present.then(|| ap::Image {
                    url: facts.thumbnail_url_original.clone(),
                    content_type: attachment
                        .thumbnail_content_type
                        .clone()
                        .unwrap_or_default(),
                    meta: None,
                    description: facts.description.clone(),
                }),
            }
        })
        .collect())
}

async fn preview_links(pool: &PgPool, status_id: i64) -> AppResult<Vec<String>> {
    let relations =
        crate::models::preview_cards_status::PreviewCardsStatus::for_status(pool, status_id)
            .await?;
    let mut links = Vec::with_capacity(relations.len());
    for relation in relations {
        let card =
            crate::models::preview_card::PreviewCard::find(pool, relation.preview_card_id).await?;
        links.push(card.original_url(relation.url.as_deref()).to_owned());
    }
    Ok(links)
}

async fn tags(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    author: &AccountRow,
) -> AppResult<Vec<ap::Doc>> {
    let mut docs = Vec::new();

    let mentioned_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT account_id FROM mentions WHERE status_id = $1 AND silent = FALSE \
         ORDER BY id ASC",
    )
    .bind(row.id)
    .fetch_all(pool)
    .await?;
    for mentioned in account::find_by_ids(pool, &mentioned_ids).await? {
        docs.push(ap::mention(
            &renderer.ctx,
            &ap::Mention {
                account: account_ref(&mentioned),
                acct: mentioned.acct(),
            },
        ));
    }

    let hashtags: Vec<String> = sqlx::query_scalar(
        "SELECT tags.name FROM statuses_tags JOIN tags ON tags.id = statuses_tags.tag_id \
         WHERE statuses_tags.status_id = $1 ORDER BY tags.id ASC",
    )
    .bind(row.id)
    .fetch_all(pool)
    .await?;
    for name in hashtags {
        docs.push(ap::tag(&renderer.ctx, &ap::Tag { name }));
    }

    let emoji_text = format!("{} {}", row.text, row.spoiler_text);
    for record in crate::models::custom_emoji::CustomEmojiRow::from_text(
        pool,
        redis,
        &emoji_text,
        author.domain.as_deref(),
    )
    .await?
    {
        docs.push(ap::emoji(&renderer.ctx, &emoji_facts(renderer, &record)));
    }

    for tagged in crate::models::tagged_object::TaggedObject::for_status(pool, row.id).await? {
        let Some(collection) = tagged.collection(pool).await? else {
            continue;
        };
        let Some(collection_account) = account::find_by_id(pool, collection.account_id).await?
        else {
            continue;
        };
        docs.push(ap::featured_collection(
            &renderer.ctx,
            &featured_collection_facts(pool, &collection, &collection_account).await?,
        ));
    }

    Ok(docs)
}

pub async fn featured_collection_facts(
    pool: &PgPool,
    collection: &crate::models::collection::Collection,
    collection_account: &AccountRow,
) -> AppResult<ap::FeaturedCollection> {
    let collection_ref = ap::CollectionRef {
        id: collection.id,
        local: collection.local,
        uri: collection.uri.clone(),
        url: collection.url.clone(),
        account: account_ref(collection_account),
        account_id: collection.account_id,
    };

    let accepted = crate::models::collection_item::CollectionItem::accepted_for_collection(
        pool,
        collection.id,
    )
    .await?;

    let mut items = Vec::with_capacity(accepted.len());
    for item in &accepted {
        let Some(account_id) = item.account_id else {
            continue;
        };
        let Some(featured) = account::find_by_id(pool, account_id).await? else {
            continue;
        };
        items.push(ap::FeaturedItem {
            id: item.id,
            local: item.uri.is_none(),
            uri: item.uri.clone(),
            account: account_ref(&featured),
            account_id: featured.id,
            approval_uri: item.approval_uri.clone(),
            created_at: item.created_at.and_utc().timestamp(),
            collection: collection_ref.clone(),
        });
    }

    Ok(ap::FeaturedCollection {
        collection: collection_ref,
        name: Some(collection.name.clone()),
        description: collection.description.clone(),
        language: collection.language.clone(),
        sensitive: collection.sensitive,
        discoverable: collection.discoverable,
        created_at: collection.created_at.and_utc().timestamp(),
        updated_at: collection.updated_at.and_utc().timestamp(),
        total_items: accepted.len() as i64,
        topic: collection_topic(pool, collection.tag_id).await?,
        items,
    })
}

pub fn emoji_facts(
    renderer: &Renderer,
    record: &crate::models::custom_emoji::CustomEmojiRow,
) -> ap::Emoji {
    let attachment = record.image_attachment();
    ap::Emoji {
        id: record.id,
        local: record.domain.is_none(),
        uri: record.uri.clone(),
        shortcode: record.shortcode.clone(),
        updated_at: record.updated_at.and_utc().timestamp(),
        image: ap::Image {
            url: attachment
                .url(&renderer.paperclip, None, Default::default())
                .unwrap_or_default(),
            content_type: record.image_content_type.clone().unwrap_or_default(),
            meta: None,
            description: None,
        },
    }
}

async fn collection_topic(pool: &PgPool, tag_id: Option<i64>) -> AppResult<Option<ap::Tag>> {
    let Some(tag_id) = tag_id else {
        return Ok(None);
    };
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM tags WHERE id = $1")
        .bind(tag_id)
        .fetch_optional(pool)
        .await?;
    Ok(name.map(|name| ap::Tag { name }))
}

async fn self_replies(pool: &PgPool, row: &StatusRow) -> AppResult<Vec<ap::SelfReply>> {
    let rows: Vec<(i64, Option<String>)> = sqlx::query_as(
        "SELECT id, uri FROM statuses \
         WHERE account_id = $1 AND in_reply_to_id = $2 \
           AND deleted_at IS NULL AND visibility IN (0, 1) \
         ORDER BY id ASC LIMIT 5",
    )
    .bind(row.account_id)
    .bind(row.id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, uri)| ap::SelfReply { id, uri })
        .collect())
}

async fn quote(pool: &PgPool, status_id: i64) -> AppResult<Option<ap::Quote>> {
    let Some(record) = crate::models::quote::Quote::find_by_status(pool, status_id).await? else {
        return Ok(None);
    };

    let quoted_status = match record.quoted_status_id {
        Some(quoted_status_id) => match StatusRow::find_by_id(pool, quoted_status_id).await? {
            Some(quoted) => {
                let quoted_author = account::find(pool, quoted.account_id).await?;
                let quoted_conversation = conversation_ref(pool, quoted.conversation_id).await?;
                Some(status_ref(&quoted, &quoted_author, quoted_conversation))
            }
            None => None,
        },
        None => None,
    };

    let quoted_account = match record.quoted_account_id {
        Some(id) => account::find_by_id(pool, id)
            .await?
            .map(|row| account_ref(&row)),
        None => None,
    };

    Ok(Some(ap::Quote {
        quoted_status,
        reference: QuoteRef {
            id: record.id,
            quoted_account,
            quoted_account_id: record.quoted_account_id,
            approval_uri: record.approval_uri.clone(),
            accepted: record.is_accepted(),
        },
    }))
}

fn interaction_policy(row: &StatusRow) -> ap::InteractionPolicy {
    let automatic = crate::app::lib::interaction_policy::InteractionPolicy::from_i64(i64::from(
        row.quote_approval_policy,
    ))
    .automatic();
    ap::InteractionPolicy {
        public: automatic.public(),
        followers: automatic.followers(),
        following: automatic.following(),
    }
}

fn date_of(value: chrono::NaiveDateTime) -> String {
    value.format("%Y-%m-%d").to_string()
}

pub async fn quote_request(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    quote_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Option<(ap::Doc, AccountRow)>> {
    let Some(record) = crate::models::quote::Quote::find(pool, quote_id).await? else {
        return Ok(None);
    };
    let author = account::find(pool, record.account_id).await?;
    let status = StatusRow::find(pool, record.status_id).await?;
    let status_conversation = conversation_ref(pool, status.conversation_id).await?;

    let quoted_status = match record.quoted_status_id {
        Some(id) => match StatusRow::find_by_id(pool, id).await? {
            Some(quoted) => {
                let quoted_author = account::find(pool, quoted.account_id).await?;
                let quoted_conversation = conversation_ref(pool, quoted.conversation_id).await?;
                Some(status_ref(&quoted, &quoted_author, quoted_conversation))
            }
            None => None,
        },
        None => None,
    };

    let quoted_account = match record.quoted_account_id {
        Some(id) => account::find_by_id(pool, id)
            .await?
            .map(|row| account_ref(&row)),
        None => None,
    };

    let doc = ap::quote_request(
        &renderer.ctx,
        &ap::QuoteRecord {
            id: record.id,
            activity_uri: record.activity_uri.clone(),
            account: account_ref(&author),
            quoted_account,
            quoted_account_id: record.quoted_account_id,
            quoted_status,
            status: status_ref(&status, &author, status_conversation),
            allow_post_inlining: true,
            status_note: Some(ap::note(
                &renderer.ctx,
                &note(pool, redis, renderer, &status, now).await?,
            )),
            approval_uri: record.approval_uri.clone(),
            approved: record.is_accepted(),
        },
    );

    Ok(Some((doc, author)))
}

pub async fn delete_quote_authorization(
    pool: &PgPool,
    renderer: &Renderer,
    record: &crate::models::quote::Quote,
) -> AppResult<Option<(ap::Doc, AccountRow)>> {
    let Some(quoted_account_id) = record.quoted_account_id else {
        return Ok(None);
    };
    let Some(quoted_account) = account::find_by_id(pool, quoted_account_id).await? else {
        return Ok(None);
    };
    let Some(quoted_status_id) = record.quoted_status_id else {
        return Ok(None);
    };
    // A discarded quoted post has its deletion federated already: upstream skips the stamp.
    let Some(quoted) = StatusRow::find_by_id(pool, quoted_status_id)
        .await?
        .filter(|quoted| quoted.deleted_at.is_none())
    else {
        return Ok(None);
    };
    let Some(status) = StatusRow::find_by_id(pool, record.status_id).await? else {
        return Ok(None);
    };

    let author = account::find(pool, status.account_id).await?;
    let quoted_author = account::find(pool, quoted.account_id).await?;
    let status_conversation = conversation_ref(pool, status.conversation_id).await?;
    let quoted_conversation = conversation_ref(pool, quoted.conversation_id).await?;

    let doc = ap::delete_quote_authorization(
        &renderer.ctx,
        &ap::QuoteRecord {
            id: record.id,
            activity_uri: record.activity_uri.clone(),
            account: account_ref(&author),
            quoted_account: Some(account_ref(&quoted_author)),
            quoted_account_id: record.quoted_account_id,
            quoted_status: Some(status_ref(&quoted, &quoted_author, quoted_conversation)),
            status: status_ref(&status, &author, status_conversation),
            allow_post_inlining: false,
            status_note: None,
            approval_uri: record.approval_uri.clone(),
            approved: record.is_accepted(),
        },
    );

    Ok(Some((doc, quoted_account)))
}

pub async fn feature_request(
    pool: &PgPool,
    renderer: &Renderer,
    collection_item_id: i64,
) -> AppResult<Option<(ap::Doc, AccountRow)>> {
    let Ok(item) =
        crate::models::collection_item::CollectionItem::find(pool, collection_item_id).await
    else {
        return Ok(None);
    };
    let Some(account_id) = item.account_id else {
        return Ok(None);
    };
    let Some(featured) = account::find_by_id(pool, account_id).await? else {
        return Ok(None);
    };
    let collection = crate::models::collection::Collection::find(pool, item.collection_id).await?;
    let collection_account = account::find(pool, collection.account_id).await?;

    let doc = ap::feature_request(
        &renderer.ctx,
        &ap::FeatureRecord {
            id: item.id,
            activity_uri: item.activity_uri.clone(),
            account: account_ref(&featured),
            account_id: featured.id,
            collection: ap::CollectionRef {
                id: collection.id,
                local: collection.local,
                uri: collection.uri.clone(),
                url: collection.url.clone(),
                account: account_ref(&collection_account),
                account_id: collection.account_id,
            },
        },
    );

    Ok(Some((doc, collection_account)))
}

pub async fn move_account(
    pool: &PgPool,
    renderer: &Renderer,
    migration_id: i64,
) -> AppResult<Option<(ap::Doc, AccountRow)>> {
    let row: Option<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT id, account_id, target_account_id FROM account_migrations WHERE id = $1",
    )
    .bind(migration_id)
    .fetch_optional(pool)
    .await?;
    let Some((id, account_id, target_account_id)) = row else {
        return Ok(None);
    };
    let Some(target_account_id) = target_account_id else {
        return Ok(None);
    };

    let account = account::find(pool, account_id).await?;
    let target = account::find(pool, target_account_id).await?;

    let doc = ap::move_account(
        &renderer.ctx,
        &ap::Move {
            id,
            account: account_ref(&account),
            target_account: account_ref(&target),
        },
    );

    Ok(Some((doc, account)))
}

pub async fn actor(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &AccountRow,
    local_domain: &str,
) -> AppResult<ap::Actor> {
    let decision = row.decision(false);
    let unavailable = decision.is_unavailable();
    let local = row.is_local();
    let signing_key = if local {
        crate::models::keypair::local_signing_key(pool, row.id, chrono::Utc::now().naive_utc())
            .await?
    } else {
        None
    };
    let public_key_uri = signing_key.as_ref().map(|keypair| {
        let account_uri = renderer
            .ctx
            .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                account_ref(row),
            ))
            .unwrap_or_else(|| row.uri.clone());
        keypair.full_uri(&account_uri)
    });
    let public_key_pem = signing_key.as_ref().map_or_else(
        || row.public_key.clone(),
        |keypair| keypair.public_key.clone(),
    );

    let summary = if unavailable {
        String::new()
    } else {
        let text = row.note.clone();
        crate::app::lib::inline_renderer::with_resolved_mentions(
            pool,
            redis,
            renderer,
            move |context| {
                crate::app::helpers::formatting_helper::account_bio_format(&text, local, context)
                    .into_string()
            },
        )
        .await?
    };

    let tags = if unavailable {
        Vec::new()
    } else {
        actor_tags(pool, redis, renderer, row).await?
    };

    let fields = if unavailable {
        Vec::new()
    } else {
        row.fields()
            .into_iter()
            .map(|field| ap::ProfileField {
                name: Some(field.name),
                value: field.value,
            })
            .collect()
    };

    let moved_to_account = match row.moved_to_account_id.filter(|_| !unavailable) {
        Some(id) => account::find_by_id(pool, id)
            .await?
            .map(|row| account_ref(&row)),
        None => None,
    };

    Ok(ap::Actor {
        account: account_ref(row),
        webfinger: decision.local_username_and_domain(local_domain),
        is_bot: row.actor_type.as_deref() == Some("Service"),
        is_group: row.actor_type.as_deref() == Some("Group"),
        unavailable,
        display_name: Some(if unavailable || is_blank(&row.display_name) {
            row.username.clone()
        } else {
            row.display_name.clone()
        }),
        locked: !unavailable && row.locked,
        discoverable: Some(!unavailable && row.discoverable.unwrap_or(false)),
        indexable: Some(!unavailable && row.indexable),
        is_discoverable: row.discoverable.unwrap_or(false),
        is_locked: row.locked,
        memorial: row.memorial,
        show_featured: row.show_featured,
        show_media: row.show_media,
        show_media_replies: row.show_media_replies,
        created_at: row
            .created_at
            .date()
            .and_hms_opt(0, 0, 0)
            .unwrap_or(row.created_at)
            .and_utc()
            .timestamp(),
        summary,
        tags,
        fields,
        attribution_domains: row.attribution_domains.clone().unwrap_or_default(),
        moved: moved_to_account.is_some(),
        moved_to_account,
        also_known_as: if unavailable {
            Vec::new()
        } else {
            row.also_known_as().to_vec()
        },
        suspended: decision.is_suspended(),
        avatar: actor_image(
            renderer,
            row.avatar_file_name.as_deref(),
            row.avatar_attachment(),
            row.avatar_content_type.as_deref(),
            &row.avatar_description,
            unavailable,
        ),
        header: actor_image(
            renderer,
            row.header_file_name.as_deref(),
            row.header_attachment(),
            row.header_content_type.as_deref(),
            &row.header_description,
            unavailable,
        ),
        public_key_uri,
        public_key_pem,
    })
}

fn actor_image(
    renderer: &Renderer,
    file_name: Option<&str>,
    attachment: crate::support::paperclip::attachment::Attachment,
    content_type: Option<&str>,
    description: &str,
    unavailable: bool,
) -> Option<ap::Image> {
    if unavailable || file_name.is_none_or(is_blank) {
        return None;
    }
    Some(ap::Image {
        url: attachment
            .url(&renderer.paperclip, Some("original"), Default::default())
            .unwrap_or_default(),
        content_type: content_type.unwrap_or_default().to_owned(),
        meta: None,
        description: Some(description.to_owned()).filter(|value| !value.is_empty()),
    })
}

async fn actor_tags(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &AccountRow,
) -> AppResult<Vec<ap::Doc>> {
    let mut docs = Vec::new();

    let emoji_text = format!("{} {}", row.display_name, row.note);
    for record in crate::models::custom_emoji::CustomEmojiRow::from_text(
        pool,
        redis,
        &emoji_text,
        row.domain.as_deref(),
    )
    .await?
    {
        docs.push(ap::emoji(&renderer.ctx, &emoji_facts(renderer, &record)));
    }

    let hashtags: Vec<String> = sqlx::query_scalar(
        "SELECT tags.name FROM tags JOIN accounts_tags ON accounts_tags.tag_id = tags.id \
         WHERE accounts_tags.account_id = $1 ORDER BY tags.id ASC",
    )
    .bind(row.id)
    .fetch_all(pool)
    .await?;
    for name in hashtags {
        docs.push(ap::tag(&renderer.ctx, &ap::Tag { name }));
    }

    Ok(docs)
}

pub async fn update_actor(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &AccountRow,
    local_domain: &str,
) -> AppResult<ap::Doc> {
    let facts = actor(pool, redis, renderer, row, local_domain).await?;
    Ok(ap::update_actor(
        &renderer.ctx,
        &ap::UpdateActor {
            account: account_ref(row),
            updated_at: row.updated_at.and_utc().timestamp(),
            object: ap::actor(&renderer.ctx, &facts),
        },
    ))
}

pub async fn delete_actor(renderer: &Renderer, row: &AccountRow) -> AppResult<ap::Doc> {
    Ok(ap::delete_actor(
        &renderer.ctx,
        &ap::DeleteActor {
            account: account_ref(row),
        },
    ))
}
