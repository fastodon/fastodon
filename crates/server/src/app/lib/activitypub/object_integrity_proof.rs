use chrono::{DateTime, Utc};
use openssl::pkey::{PKey, Public};
use openssl::sign::Verifier;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::activitypub_tag_manager::Uris;
use crate::app::lib::tag_manager::TagManager;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::keypair::{self, FromKeyid, TYPE_ED25519, TYPE_ML_DSA_44};

/// `VerificationResult`: the signing actor and the document the proof covers.
#[derive(Debug, Clone)]
pub struct VerificationResult {
    pub actor: AccountRow,
    pub verified_document: Value,
}

pub async fn verify(
    pool: &PgPool,
    uris: &Uris,
    tag_manager: &TagManager,
    ostatus: &crate::app::lib::ostatus::tag_manager::OStatusTagManager,
    document: &Value,
    now: DateTime<Utc>,
) -> AppResult<Option<VerificationResult>> {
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
    let Ok(public_key) = PKey::public_key_from_pem(keypair.public_key.as_bytes()) else {
        return Ok(None);
    };
    let Some(verified_document) = verified_document(document, cryptosuite, &signature, &public_key)
    else {
        return Ok(None);
    };
    Ok(crate::models::account::find_by_id(pool, keypair.account_id)
        .await?
        .map(|actor| VerificationResult {
            actor,
            verified_document,
        }))
}

/// `verify_eddsa_jcs_2022` and `verify_mldsa44_jcs_2024`: the unsecured document, if the proof
/// holds for it.
fn verified_document(
    document: &Value,
    cryptosuite: &str,
    signature: &[u8],
    public_key: &PKey<Public>,
) -> Option<Value> {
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
    let mut verifier = Verifier::new_without_digest(public_key).ok()?;
    verifier
        .verify_oneshot(signature, &data)
        .unwrap_or(false)
        .then_some(unsecured)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verified_document_is_what_the_proof_covers() {
        let key = PKey::generate_ed25519().unwrap();
        let public_key = PKey::public_key_from_raw_bytes(
            &key.raw_public_key().unwrap(),
            openssl::pkey::Id::ED25519,
        )
        .unwrap();
        let signed_context = serde_json::json!([
            "https://www.w3.org/ns/activitystreams",
            "https://w3id.org/security/data-integrity/v2"
        ]);
        let proof = serde_json::json!({
            "@context": signed_context,
            "type": "DataIntegrityProof",
            "cryptosuite": "eddsa-jcs-2022",
            "proofPurpose": "assertionMethod",
            "verificationMethod": "https://example.com/users/alice#ed25519-key"
        });
        let signed = serde_json::json!({
            "@context": signed_context,
            "type": "Create",
            "actor": "https://example.com/users/alice"
        });
        let mut data =
            openssl::sha::sha256(&serde_json_canonicalizer::to_vec(&proof).unwrap()).to_vec();
        data.extend_from_slice(&openssl::sha::sha256(
            &serde_json_canonicalizer::to_vec(&signed).unwrap(),
        ));
        let signature = openssl::sign::Signer::new_without_digest(&key)
            .unwrap()
            .sign_oneshot_to_vec(&data)
            .unwrap();

        // A context added after the signed ones still verifies, but isn't part of the result.
        let mut document = signed.clone();
        document["@context"]
            .as_array_mut()
            .unwrap()
            .push("https://example.com/redefines-terms".into());
        document["proof"] = proof;
        assert_eq!(
            verified_document(&document, "eddsa-jcs-2022", &signature, &public_key),
            Some(signed)
        );
        assert_eq!(
            verified_document(&document, "eddsa-jcs-2022", &[0; 64], &public_key),
            None
        );
    }
}
