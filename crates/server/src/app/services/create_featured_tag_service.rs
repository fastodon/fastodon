use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::activitypub::linked_data_signature::SigningCreator;
use crate::app::lib::activitypub::tag_manager::{AccountRef, Target};
use crate::app::serializers::ap_serializer::{self, Ctx, FeaturedHashtag, Hashtag};
use crate::app::services::payloadable::{self, SignOptions};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::featured_tag::FeaturedTag;
use crate::models::tag::TagRow;
use crate::vendor::json_ld::context::DocumentLoader;

#[derive(Clone, Copy)]
pub enum NameOrTag<'a> {
    Name(&'a str),
    Tag(&'a TagRow),
}

pub struct PayloadContext<'a> {
    pub serializer: &'a Ctx,
    pub loader: &'a dyn DocumentLoader,
    pub authorized_fetch_mode: bool,
    pub created: &'a str,
}

pub enum Outcome {
    Persisted {
        featured_tag: FeaturedTag,
        created: bool,
    },
    Invalid {
        account_id: i64,
        name: Option<String>,
        tag_id: Option<i64>,
        error: String,
    },
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    name_or_tag: NameOrTag<'_>,
    raise_error: bool,
    context: &PayloadContext<'_>,
) -> AppResult<Outcome> {
    if !account.is_local() {
        return Err(AppError::Internal("ArgumentError".to_owned()));
    }

    let existing = match name_or_tag {
        NameOrTag::Name(name) => {
            let normalized = crate::models::featured_tag::normalize_name(name);
            FeaturedTag::by_name(
                pool,
                account.id,
                &crate::models::tag::normalize_name(&normalized),
            )
            .await?
        }
        NameOrTag::Tag(tag) => FeaturedTag::find_by_pair(pool, account.id, tag.id).await?,
    };
    if let Some(featured_tag) = existing {
        return Ok(Outcome::Persisted {
            featured_tag,
            created: false,
        });
    }

    let created = match name_or_tag {
        NameOrTag::Name(name) => FeaturedTag::create_indexed(pool, redis, account.id, name).await,
        NameOrTag::Tag(tag) => FeaturedTag::create_for_tag(pool, account.id, tag).await,
    };
    let featured_tag = match created {
        Ok(featured_tag) => featured_tag,
        Err(AppError::Validation(error)) if !raise_error => {
            let (name, tag_id) = match name_or_tag {
                NameOrTag::Name(name) => {
                    let name = crate::models::featured_tag::normalize_name(name);
                    let tag_id = TagRow::find_normalized(pool, &name)
                        .await?
                        .map(|tag| tag.id);
                    (Some(name), tag_id)
                }
                NameOrTag::Tag(tag) => (None, Some(tag.id)),
            };
            return Ok(Outcome::Invalid {
                account_id: account.id,
                name,
                tag_id,
                error,
            });
        }
        Err(error) => return Err(error),
    };

    let tag = TagRow::find(pool, featured_tag.tag_id).await?;
    let payload = build_payload(pool, account, &featured_tag, &tag, context, true).await?;
    workers::perform_async(
        redis,
        workers::activitypub_account_raw_distribution(),
        vec![serde_json::json!(payload), serde_json::json!(account.id)],
    )
    .await?;

    Ok(Outcome::Persisted {
        featured_tag,
        created: true,
    })
}

pub async fn build_payload(
    pool: &PgPool,
    account: &AccountRow,
    featured_tag: &FeaturedTag,
    tag: &TagRow,
    context: &PayloadContext<'_>,
    add: bool,
) -> AppResult<String> {
    let account_ref = account_ref(account);
    let record = FeaturedHashtag {
        tag: Hashtag {
            display_name: featured_tag.display_name(tag),
            name: tag.name.clone(),
            featured_tag: None,
        },
        account: account_ref.clone(),
    };
    let account_uri = context
        .serializer
        .uris
        .uri_for(&Target::Account(account_ref.clone()))
        .unwrap_or_else(|| account.uri.clone());
    let signer = match crate::models::keypair::local_signing_material(
        pool,
        account.id,
        &account_uri,
        chrono::Utc::now().naive_utc(),
    )
    .await?
    {
        Some(key) => SigningCreator {
            key_uri: key.key_id,
            public_key: key.public_key,
            private_key: Some(key.private_key),
        },
        None => SigningCreator {
            key_uri: context
                .serializer
                .uris
                .key_uri_for(&Target::Account(account_ref)),
            public_key: account.public_key.clone(),
            private_key: None,
        },
    };
    let doc = if add {
        ap_serializer::add_hashtag(context.serializer, &record)
    } else {
        ap_serializer::remove_hashtag(context.serializer, &record)
    };
    let value = payloadable::serialize_payload(
        &doc,
        featured_tag.sign(),
        &SignOptions {
            signer: Some(&signer),
            sign_with: None,
            always_sign: false,
        },
        context.authorized_fetch_mode,
        context.created,
        context.loader,
    )
    .await
    .map_err(|error| AppError::Internal(format!("{error:?}")))?;
    Ok(serde_json::to_string(&value)?)
}

pub fn account_ref(account: &AccountRow) -> AccountRef {
    AccountRef {
        id: account.id,
        username: account.username.clone(),
        local: account.is_local(),
        instance_actor: account.is_instance_actor(),
        numeric_ap_id: account.is_numeric_ap_id(),
        uri: (!account.uri.is_empty()).then(|| account.uri.clone()),
        url: account.url.clone(),
        followers_url: (!account.followers_url.is_empty()).then(|| account.followers_url.clone()),
    }
}
