use std::future::Future;

use chrono::{DateTime, Utc};

use serde_json::Value;

use sqlx::PgPool;

use crate::app::lib::activitypub::activity::{
    accept, add, announce, block, create, delete, feature_request, flag, follow, like,
    quote_request, r#move, reject, remove, undo, update,
};
use crate::app::lib::activitypub::object_integrity_proof::VerificationResult;
use crate::app::lib::activitypub_activity::{
    Activity, ActivityAccount, ActivityOptions, ActivityType,
};
use crate::app::lib::activitypub_tag_manager;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::keypair::{self, FromKeyid};
use crate::vendor::json_ld::context::DocumentLoader;

pub trait ActorVerifier {
    fn verify_actor(&self, json: &Value) -> impl Future<Output = AppResult<Option<AccountRow>>>;

    fn verify_object_integrity_proof(
        &self,
        _json: &Value,
        _context: &mut Context<'_>,
        _storage: &crate::models::concerns::attachmentable::Storage<'_>,
    ) -> impl Future<Output = AppResult<Option<VerificationResult>>> {
        async { Ok(None) }
    }
}

pub struct DatabaseActorVerifier<'a> {
    pub pool: &'a PgPool,
    pub uris: &'a activitypub_tag_manager::Uris,
    pub tag_manager: &'a TagManager,
    pub ostatus: &'a OStatusTagManager,
    pub loader: &'a dyn DocumentLoader,
    pub now: DateTime<Utc>,
}

impl ActorVerifier for DatabaseActorVerifier<'_> {
    async fn verify_actor(&self, json: &Value) -> AppResult<Option<AccountRow>> {
        // The key is looked up by the creator of the options compacted against the identity
        // context, as `verify_actor!` reads it.
        let Ok(Some(options)) =
            crate::app::lib::activitypub::linked_data_signature::LinkedDataSignature::new(
                json.clone(),
            )
            .verifiable_signature_options_detached(self.loader)
            .await
        else {
            return Ok(None);
        };
        let creators = crate::app::lib::activitypub::linked_data_signature::creator_uris(
            options.get("creator"),
        )
        .unwrap_or_default();
        let mut material = None;
        for creator in creators {
            let found = keypair::from_keyid(
                self.pool,
                creator,
                self.uris,
                self.tag_manager,
                self.ostatus,
            )
            .await?;
            material = match found {
                FromKeyid::Stored(keypair) => Some(
                    crate::app::lib::activitypub::linked_data_signature::KeyMaterial {
                        actor_id: keypair.account_id,
                        public_key: keypair.public_key,
                        private_key: None,
                        revoked: keypair.revoked,
                        expires_at: keypair
                            .expires_at
                            .map(|value| value.and_utc().timestamp_millis() as f64 / 1000.0),
                        key_type: keypair.key_type,
                    },
                ),
                FromKeyid::Legacy(keypair) => Some(
                    crate::app::lib::activitypub::linked_data_signature::KeyMaterial {
                        actor_id: keypair.account_id,
                        public_key: keypair.public_key,
                        private_key: None,
                        revoked: false,
                        expires_at: None,
                        key_type: keypair.key_type,
                    },
                ),
                FromKeyid::None => None,
            };
            if material.is_some() {
                break;
            }
        }
        let Ok(verified) =
            crate::app::lib::activitypub::linked_data_signature::LinkedDataSignature::new(
                json.clone(),
            )
            .verify_actor_with_material_detached(
                material,
                self.loader,
                self.now.timestamp_millis() as f64 / 1000.0,
            )
            .await
        else {
            return Ok(None);
        };
        let crate::app::lib::activitypub::linked_data_signature::VerifyActor::Actor(account_id) =
            verified
        else {
            return Ok(None);
        };
        crate::models::account::find_by_id(self.pool, account_id).await
    }

    async fn verify_object_integrity_proof(
        &self,
        json: &Value,
        context: &mut Context<'_>,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
    ) -> AppResult<Option<VerificationResult>> {
        if let Some(key_uri) = json
            .get("proof")
            .and_then(Value::as_object)
            .and_then(|proof| proof.get("verificationMethod"))
            .and_then(Value::as_str)
        {
            if matches!(
                keypair::from_keyid(
                    self.pool,
                    key_uri,
                    self.uris,
                    self.tag_manager,
                    self.ostatus,
                )
                .await?,
                FromKeyid::None
            ) {
                let _ = crate::app::services::activitypub_fetch_remote_key_service::call(
                    context, storage, key_uri, true,
                )
                .await?;
            }
        }
        crate::app::lib::activitypub::object_integrity_proof::verify(
            self.pool,
            self.uris,
            self.tag_manager,
            self.ostatus,
            json,
            self.now,
        )
        .await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemOutcome {
    UnknownActivity,
    Accept(accept::Outcome),
    Add(add::Outcome),
    Announce(announce::Outcome),
    Block(block::Outcome),
    Create(create::Outcome),
    Delete(delete::Outcome),
    FeatureRequest(feature_request::Outcome),
    Flag(flag::Outcome),
    Follow(follow::Outcome),
    Like(like::Outcome),
    Move(r#move::Outcome),
    QuoteRequest(quote_request::Outcome),
    Reject(reject::Outcome),
    Remove(remove::Outcome),
    Undo(undo::Outcome),
    Update(update::Outcome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    InvalidJson,
    NotObject,
    UnsupportedContext,
    UnverifiedActor,
    SuspendedActor,
    LocalActor,
    Processed(Vec<ItemOutcome>),
}

pub use crate::app::services::activitypub_context::Context;

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    body: &str,
    mut account: AccountRow,
    mut options: ActivityOptions,
) -> AppResult<Outcome> {
    let Ok(original_json) = serde_json::from_str::<Value>(body) else {
        return Ok(Outcome::InvalidJson);
    };
    if !original_json.is_object() {
        return Ok(Outcome::NotObject);
    }
    crate::app::lib::activitypub::opentelemetry::decorate_current_span(&original_json);

    let mut original_json = original_json;
    let mut json = if original_json.get("signature").is_some_and(Value::is_object) {
        let compacted = if crate::app::helpers::json_ld_helper::jsonld_within_limits(&original_json)
        {
            crate::app::helpers::json_ld_helper::compact_detached(&original_json, context.loader)
                .await
                .ok()
        } else {
            None
        };
        match compacted {
            // Unsupported features can be aliased, so re-check after compaction
            Some(compacted)
                if crate::app::helpers::json_ld_helper::jsonld_within_limits(&compacted) =>
            {
                compacted
            }
            _ => without_signature(&original_json),
        }
    } else if crate::app::helpers::json_ld_helper::jsonld_within_limits(&original_json) {
        original_json.clone()
    } else {
        without_signature(&original_json)
    };

    if !crate::app::helpers::json_ld_helper::supported_context(
        Some(&json),
        activitypub_tag_manager::CONTEXT,
    ) {
        return Ok(Outcome::UnsupportedContext);
    }

    if different_actor(&json, &account) {
        // This has been relayed by a different account. Record where it's coming from and try
        // to verify proof of the activity.
        let relayed_through_actor = crate::app::lib::activitypub_activity::RelayedActor {
            id: account.id,
            uri: account.uri.clone(),
            inbox_url: account.inbox_url.clone(),
        };

        let ld_account = actor_from_verified_ld_signature(verifier, context, &json).await?;

        // If Linked Data Signature verification failed, throw away the signature as other
        // parts of the code use its presence as an indication of whether to forward the
        // activity (don't throw away compaction though, it is still useful)
        if ld_account.is_none() {
            if let Some(object) = json.as_object_mut() {
                object.shift_remove("signature");
            }

            // Removing the signature is safe for FEP-8b32 Object Integrity Proofs
            original_json = without_signature(&original_json);
        } else {
            options.forwardable_json = Some(json.clone());
        }

        // Regardless of Linked-Data verification, verify FEP-8b32 Object Integrity Proofs in
        // order to forward them.
        let mut verified = ld_account;
        if let Some(result) =
            verify_object_integrity_proof(verifier, context, storage, &json, &original_json).await?
        {
            // Keep the original JSON around (potentially without `signature`) to be forwarded
            // without breaking FEP-8b32 verification
            options.forwardable_json = Some(original_json.clone());

            // If the activity was already verified using Linked-Data Signatures, prefer that.
            if verified.is_none() {
                verified = Some(result.actor);

                // What was verified is not necessarily the compacted JSON-LD from earlier, if
                // things were added on: use what the proof covers
                json = result.verified_document;
            }
        }

        let Some(verified) = verified else {
            return Ok(Outcome::UnverifiedActor);
        };
        options.relayed_through_actor = Some(relayed_through_actor);
        account = verified;
        if different_actor(&json, &account) {
            return Ok(Outcome::UnverifiedActor);
        }
    } else if truthy(original_json.get("signature")) || truthy(original_json.get("proof")) {
        options.forwardable_json = Some(original_json.clone());
    }

    if account.suspended_at.is_some() && !activity_allowed_while_suspended(&json) {
        return Ok(Outcome::SuspendedActor);
    }
    if account.is_local() {
        return Ok(Outcome::LocalActor);
    }

    let outcome =
        perform_activity(verifier, context, storage, json, &account, options.clone()).await?;
    let outcomes = if outcome == ItemOutcome::UnknownActivity {
        Vec::new()
    } else {
        vec![outcome]
    };
    Ok(Outcome::Processed(outcomes))
}

fn without_signature(json: &Value) -> Value {
    let mut value = json.clone();
    if let Some(object) = value.as_object_mut() {
        object.shift_remove("signature");
    }
    value
}

fn actor_uri(json: &Value) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(
        json.get("actor").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}

fn different_actor(json: &Value, account: &AccountRow) -> bool {
    actor_uri(json).is_some_and(|uri| uri != account.uri)
}

fn truthy(value: Option<&Value>) -> bool {
    !matches!(value, None | Some(Value::Null) | Some(Value::Bool(false)))
}

async fn actor_from_verified_ld_signature<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    json: &Value,
) -> AppResult<Option<AccountRow>> {
    let Some(signature) = json.get("signature").and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(Value::String(creator)) = crate::app::helpers::json_ld_helper::value_or_id(
        signature.get("creator").unwrap_or(&Value::Null),
    ) else {
        return Ok(None);
    };
    if crate::app::helpers::domain_control_helper::domain_not_allowed_db(
        context.pool,
        context.config,
        &creator,
    )
    .await?
    {
        return Ok(None);
    }
    verifier.verify_actor(json).await
}

async fn verify_object_integrity_proof<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    json: &Value,
    original_json: &Value,
) -> AppResult<Option<VerificationResult>> {
    if original_json.get("actor") != json.get("actor") {
        return Ok(None);
    }
    let Some(proof) = original_json.get("proof").and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(verification_method) = proof.get("verificationMethod").and_then(Value::as_str) else {
        return Ok(None);
    };
    if crate::app::helpers::domain_control_helper::domain_not_allowed_db(
        context.pool,
        context.config,
        verification_method,
    )
    .await?
    {
        return Ok(None);
    }

    // Verification is done on the original JSON without a signature
    verifier
        .verify_object_integrity_proof(&without_signature(original_json), context, storage)
        .await
}

fn activity_allowed_while_suspended(json: &Value) -> bool {
    matches!(
        json.get("type").and_then(Value::as_str),
        Some("Delete" | "Reject" | "Undo" | "Update")
    )
}

pub async fn perform_activity<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    item: Value,
    account: &AccountRow,
    options: ActivityOptions,
) -> AppResult<ItemOutcome> {
    let Some((kind, mut activity)) = Activity::factory(
        item,
        ActivityAccount {
            id: account.id,
            uri: account.uri.clone(),
        },
        options,
    ) else {
        return Ok(ItemOutcome::UnknownActivity);
    };

    match kind {
        ActivityType::Accept => Ok(ItemOutcome::Accept(
            accept::perform(
                &activity,
                context.pool,
                context.redis,
                context.tag_manager,
                context.ostatus,
                context.ap_ctx,
                context.now,
            )
            .await?,
        )),
        ActivityType::Add => Ok(ItemOutcome::Add(
            add::perform(verifier, context, storage, &activity).await?,
        )),
        ActivityType::Announce => Ok(ItemOutcome::Announce(
            announce::perform(verifier, context, storage, &activity).await?,
        )),
        ActivityType::Block => Ok(ItemOutcome::Block(
            block::perform(
                &activity,
                context.pool,
                context.redis,
                context.tag_manager,
                context.ostatus,
                context.ap_ctx,
            )
            .await?,
        )),
        ActivityType::Create => Ok(ItemOutcome::Create(
            create::perform(verifier, context, storage, &mut activity).await?,
        )),
        ActivityType::Delete => Ok(ItemOutcome::Delete(
            delete::perform(context, storage, &activity).await?,
        )),
        ActivityType::FeatureRequest => Ok(ItemOutcome::FeatureRequest(
            feature_request::perform(context, &activity).await?,
        )),
        ActivityType::Flag => Ok(ItemOutcome::Flag(
            flag::perform(
                &activity,
                context.pool,
                context.redis,
                context.tag_manager,
                context.ostatus,
                context.ap_ctx,
            )
            .await?,
        )),
        ActivityType::Follow => Ok(ItemOutcome::Follow(
            follow::perform(
                &activity,
                context.pool,
                context.redis,
                context.tag_manager,
                context.ostatus,
                context.ap_ctx,
            )
            .await?,
        )),
        ActivityType::Like => Ok(ItemOutcome::Like(
            like::perform(
                &activity,
                context.pool,
                context.redis,
                context.tag_manager,
                context.ostatus,
                context.now,
            )
            .await?,
        )),
        ActivityType::Move => Ok(ItemOutcome::Move(
            r#move::perform(context, storage, &activity).await?,
        )),
        ActivityType::QuoteRequest => Ok(ItemOutcome::QuoteRequest(
            quote_request::perform(verifier, context, storage, &activity).await?,
        )),
        ActivityType::Reject => Ok(ItemOutcome::Reject(
            reject::perform(
                &activity,
                context.pool,
                context.redis,
                context.tag_manager,
                context.ostatus,
                context.ap_ctx,
            )
            .await?,
        )),
        ActivityType::Undo => Ok(ItemOutcome::Undo(
            undo::perform(context, storage, &activity).await?,
        )),
        ActivityType::Remove => Ok(ItemOutcome::Remove(
            remove::perform(
                &activity,
                context.pool,
                context.redis,
                context.tag_manager,
                context.ostatus,
            )
            .await?,
        )),
        ActivityType::Update => Ok(ItemOutcome::Update(
            update::perform(verifier, context, storage, &mut activity).await?,
        )),
    }
}
