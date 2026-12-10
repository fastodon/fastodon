use chrono::{DateTime, Utc};
use openssl::pkey::PKey;
use openssl::sign::Verifier;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::activitypub_tag_manager::Uris;
use crate::app::lib::tag_manager::TagManager;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::keypair::{self, FromKeyid, TYPE_ED25519, TYPE_ML_DSA_44};

pub async fn verify_actor(
    pool: &PgPool,
    uris: &Uris,
    tag_manager: &TagManager,
    ostatus: &crate::app::lib::ostatus::tag_manager::OStatusTagManager,
    document: &Value,
    now: DateTime<Utc>,
) -> AppResult<Option<AccountRow>> {
    let Some(proof) = document.get("proof").and_then(Value::as_object) else {
        return Ok(None);
    };
    if proof.get("type").and_then(Value::as_str) != Some("DataIntegrityProof")
        || proof.get("proofPurpose").and_then(Value::as_str) != Some("assertionMethod")
    {
        return Ok(None);
    }
    if proof
        .get("expires")
        .and_then(Value::as_str)
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .is_some_and(|expires| expires <= now)
    {
        return Ok(None);
    }
    let Some(key_uri) = proof.get("verificationMethod").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Some(proof_value) = proof.get("proofValue").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Some(cryptosuite) = proof.get("cryptosuite").and_then(Value::as_str) else {
        return Ok(None);
    };
    let found = keypair::from_keyid(pool, key_uri, uris, tag_manager, ostatus).await?;
    let FromKeyid::Stored(keypair) = found else {
        return Ok(None);
    };
    if !keypair.usable(now.naive_utc()) {
        return Ok(None);
    }
    let valid_type = match cryptosuite {
        "eddsa-jcs-2022" => keypair.key_type == TYPE_ED25519,
        "mldsa44-jcs-2024" => keypair.key_type == TYPE_ML_DSA_44,
        _ => false,
    };
    if !valid_type {
        return Ok(None);
    }
    let Ok((_, signature)) = multibase::decode(proof_value) else {
        return Ok(None);
    };
    let Some(data) = verification_data(document, cryptosuite) else {
        return Ok(None);
    };
    let Ok(public_key) = PKey::public_key_from_pem(keypair.public_key.as_bytes()) else {
        return Ok(None);
    };
    let Ok(mut verifier) = Verifier::new_without_digest(&public_key) else {
        return Ok(None);
    };
    if !verifier.verify_oneshot(&signature, &data).unwrap_or(false) {
        return Ok(None);
    }
    crate::models::account::find_by_id(pool, keypair.account_id).await
}

fn verification_data(document: &Value, cryptosuite: &str) -> Option<Vec<u8>> {
    let mut unsecured = document.clone();
    let proof = unsecured.as_object_mut()?.shift_remove("proof")?;
    let mut proof_options = proof.as_object()?.clone();
    proof_options.shift_remove("proofValue");
    if cryptosuite == "eddsa-jcs-2022" {
        if let Some(proof_context) = proof_options.get("@context") {
            let proof_context = proof_context.as_array()?;
            let document_context = unsecured.get("@context")?.as_array()?;
            if document_context.get(..proof_context.len()) != Some(proof_context.as_slice()) {
                return None;
            }
            unsecured
                .as_object_mut()?
                .insert("@context".to_owned(), Value::Array(proof_context.clone()));
        }
    } else {
        proof_options.insert("@context".to_owned(), unsecured.get("@context")?.clone());
    }
    let transformed = serde_json_canonicalizer::to_vec(&unsecured).ok()?;
    let configured = serde_json_canonicalizer::to_vec(&Value::Object(proof_options)).ok()?;
    let mut data = Vec::with_capacity(64);
    data.extend_from_slice(&openssl::sha::sha256(&configured));
    data.extend_from_slice(&openssl::sha::sha256(&transformed));
    Some(data)
}
