use crate::vendor::ruby_string::is_blank;
use openssl::hash::MessageDigest;
use openssl::pkey::{PKey, Private, Public};
use openssl::sign::{Signer, Verifier};
use serde_json::{Map, Value};

use crate::vendor::base64;
use crate::vendor::json_ld::context::DocumentLoader;
use crate::vendor::json_ld::JsonLdError;

pub const CONTEXT: &str = "https://w3id.org/identity/v1";
pub const SIGNATURE_CONTEXT: &str = "https://w3id.org/security/v1";

pub const SIGNATURE_TYPE: &str = "RsaSignature2017";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyActor {
    Nil,
    False,
    Actor(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyMaterial {
    pub actor_id: i64,
    pub public_key: String,
    pub private_key: Option<String>,
    pub revoked: bool,
    pub expires_at: Option<f64>,
    /// `Keypair#type`; Linked Data Signatures are only ever verified with RSA keys.
    pub key_type: i32,
}

impl KeyMaterial {
    pub fn usable(&self, now: f64) -> bool {
        !self.revoked && !matches!(self.expires_at, Some(at) if at < now)
    }

    fn pem(&self) -> &str {
        self.private_key.as_deref().unwrap_or(&self.public_key)
    }

    fn public(&self) -> Option<PKey<Public>> {
        let pem = self.pem();
        let rsa = openssl::rsa::Rsa::public_key_from_pem(pem.as_bytes())
            .or_else(|_| {
                openssl::rsa::Rsa::private_key_from_pem(pem.as_bytes()).and_then(|key| {
                    openssl::rsa::Rsa::from_public_components(
                        key.n().to_owned()?,
                        key.e().to_owned()?,
                    )
                })
            })
            .ok()?;
        PKey::from_rsa(rsa).ok()
    }
}

pub trait KeyResolver {
    fn find_by_keyid(&self, uris: &[&str]) -> Option<KeyMaterial>;

    fn fetch_remote_key(&self, uris: &[&str]) -> Option<KeyMaterial>;
}

pub fn creator_uris(creator: Option<&Value>) -> Option<Vec<&str>> {
    match creator {
        Some(Value::String(uri)) => Some(vec![uri.as_str()]),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str())
            .collect::<Option<Vec<_>>>(),
        None | Some(Value::Null) => Some(Vec::new()),
        Some(_) => None,
    }
}

#[derive(Debug, Clone)]
pub struct SigningCreator {
    pub key_uri: String,
    pub public_key: String,
    pub private_key: Option<String>,
}

impl SigningCreator {
    /// A job's `sign_with` option: a bare private key, signed as `#main-key`, or a stored
    /// keypair's attributes, signed with its local fragment or URI.
    pub fn from_sign_with(value: &serde_json::Value, account_uri: &str) -> Option<Self> {
        match value {
            serde_json::Value::String(private_key) => Some(Self {
                key_uri: format!("{account_uri}#main-key"),
                public_key: String::new(),
                private_key: Some(private_key.clone()),
            }),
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
                Some(Self {
                    key_uri,
                    public_key: keypair
                        .get("public_key")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    private_key: Some(private_key),
                })
            }
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum SignError {
    JsonLd(JsonLdError),
    NoPrivateKey,
    Openssl(openssl::error::ErrorStack),
}

impl From<JsonLdError> for SignError {
    fn from(error: JsonLdError) -> Self {
        SignError::JsonLd(error)
    }
}

impl From<openssl::error::ErrorStack> for SignError {
    fn from(error: openssl::error::ErrorStack) -> Self {
        SignError::Openssl(error)
    }
}

pub struct LinkedDataSignature {
    json: Value,
}

impl LinkedDataSignature {
    pub fn new(json: Value) -> Self {
        Self { json }
    }

    pub fn verify_actor(
        &self,
        resolver: &dyn KeyResolver,
        loader: &dyn DocumentLoader,
        now: f64,
    ) -> Result<VerifyActor, JsonLdError> {
        let Some(options) = self.verifiable_signature_options(loader)? else {
            return Ok(VerifyActor::Nil);
        };
        if expired(&options, now) {
            return Ok(VerifyActor::Nil);
        }

        let signature_type = options.get("type").and_then(Value::as_str);
        let signature_value = options.get("signatureValue").and_then(Value::as_str);

        if signature_type != Some(SIGNATURE_TYPE) {
            return Ok(VerifyActor::Nil);
        }

        let Some(creator_uris) = creator_uris(options.get("creator")) else {
            return Ok(VerifyActor::Nil);
        };
        let Some(signature_value) = signature_value else {
            return Ok(VerifyActor::Nil);
        };

        let mut keypair = resolver.find_by_keyid(&creator_uris);
        if keypair.as_ref().is_none_or(|key| is_blank(&key.public_key)) {
            keypair = resolver.fetch_remote_key(&creator_uris);
        }
        let Some(keypair) = keypair else {
            return Ok(VerifyActor::Nil);
        };
        self.verify_with_keypair(&options, signature_value, keypair, loader, now)
    }

    /// The `signature` options compacted against the identity context, the way
    /// `verify_actor!` reads them, or `None` when the document is not one to verify.
    pub fn verifiable_signature_options(
        &self,
        loader: &dyn DocumentLoader,
    ) -> Result<Option<Map<String, Value>>, JsonLdError> {
        let Some(signature) = self.json.get("signature").and_then(Value::as_object) else {
            return Ok(None);
        };
        if crate::app::helpers::json_ld_helper::unsupported_jsonld_features(&self.json)
            || crate::app::helpers::json_ld_helper::ambiguous_jsonld_structure(&self.json)
        {
            return Ok(None);
        }

        // `compact(signature.merge('@context' => CONTEXT), CONTEXT)`: compacts the options
        // without their own `signature` key, which is put back afterwards.
        let mut input = signature.clone();
        input.insert("@context".to_owned(), Value::String(CONTEXT.to_owned()));
        let nested = input.shift_remove("signature");
        let compacted = crate::vendor::json_ld::compact::compact_document(
            &Value::Object(input),
            &Value::String(CONTEXT.to_owned()),
            loader,
            crate::vendor::json_ld::context::Options::default(),
        )?;
        let Value::Object(mut options) = compacted else {
            return Ok(None);
        };
        options.insert("signature".to_owned(), nested.unwrap_or(Value::Null));
        Ok(Some(options))
    }

    pub fn verify_actor_with_material(
        &self,
        keypair: Option<KeyMaterial>,
        loader: &dyn DocumentLoader,
        now: f64,
    ) -> Result<VerifyActor, JsonLdError> {
        let Some(options) = self.verifiable_signature_options(loader)? else {
            return Ok(VerifyActor::Nil);
        };
        if expired(&options, now) {
            return Ok(VerifyActor::Nil);
        }
        if options.get("type").and_then(Value::as_str) != Some(SIGNATURE_TYPE) {
            return Ok(VerifyActor::Nil);
        }
        let Some(signature_value) = options.get("signatureValue").and_then(Value::as_str) else {
            return Ok(VerifyActor::Nil);
        };
        let Some(keypair) = keypair else {
            return Ok(VerifyActor::Nil);
        };
        self.verify_with_keypair(&options, signature_value, keypair, loader, now)
    }

    pub async fn verifiable_signature_options_detached(
        &self,
        loader: &dyn DocumentLoader,
    ) -> Result<Option<Map<String, Value>>, JsonLdError> {
        let signature = Self::new(self.json.clone());
        let loader = loader.boxed();
        crate::app::lib::request::detached(move || signature.verifiable_signature_options(&*loader))
            .await
    }

    pub async fn verify_actor_with_material_detached(
        self,
        keypair: Option<KeyMaterial>,
        loader: &dyn DocumentLoader,
        now: f64,
    ) -> Result<VerifyActor, JsonLdError> {
        let loader = loader.boxed();
        crate::app::lib::request::detached(move || {
            self.verify_actor_with_material(keypair, &*loader, now)
        })
        .await
    }

    fn verify_with_keypair(
        &self,
        signature_options: &Map<String, Value>,
        signature_value: &str,
        keypair: KeyMaterial,
        loader: &dyn DocumentLoader,
        now: f64,
    ) -> Result<VerifyActor, JsonLdError> {
        if !keypair.usable(now) || keypair.key_type != crate::models::keypair::TYPE_RSA {
            return Ok(VerifyActor::Nil);
        }

        let mut options = signature_options.clone();
        options.shift_remove("type");
        options.shift_remove("id");
        options.shift_remove("signatureValue");

        let options_hash = hash(&Value::Object(options), loader)?;
        let document_hash = hash(&without_signature(&self.json), loader)?;
        let to_be_verified = format!("{options_hash}{document_hash}");

        let Some(public_key) = keypair.public() else {
            return Ok(VerifyActor::False);
        };
        let Ok(mut verifier) = Verifier::new(MessageDigest::sha256(), &public_key) else {
            return Ok(VerifyActor::False);
        };
        if verifier.update(to_be_verified.as_bytes()).is_err() {
            return Ok(VerifyActor::False);
        }
        match verifier.verify(&base64::decode64(signature_value)) {
            Ok(true) => Ok(VerifyActor::Actor(keypair.actor_id)),
            Ok(false) => Ok(VerifyActor::Nil),
            Err(_) => Ok(VerifyActor::False),
        }
    }

    pub async fn sign_detached(
        self,
        creator: &SigningCreator,
        sign_with: Option<&str>,
        created: &str,
        loader: &dyn DocumentLoader,
    ) -> Result<Value, SignError> {
        let creator = creator.clone();
        let sign_with = sign_with.map(str::to_owned);
        let created = created.to_owned();
        let loader = loader.boxed();
        crate::app::lib::request::detached(move || {
            self.sign(&creator, sign_with.as_deref(), &created, &*loader)
        })
        .await
    }

    pub fn sign(
        &self,
        creator: &SigningCreator,
        sign_with: Option<&str>,
        created: &str,
        loader: &dyn DocumentLoader,
    ) -> Result<Value, SignError> {
        let mut options = Map::new();
        options.insert("type".to_owned(), Value::String(SIGNATURE_TYPE.to_owned()));
        options.insert("creator".to_owned(), Value::String(creator.key_uri.clone()));
        options.insert("created".to_owned(), Value::String(created.to_owned()));
        options.insert("expires".to_owned(), Value::String(expires_for(created)));

        let mut options_document = options.clone();
        options_document.shift_remove("type");
        options_document.shift_remove("id");
        options_document.shift_remove("signatureValue");
        options_document.insert("@context".to_owned(), Value::String(CONTEXT.to_owned()));

        let options_hash = hash(&Value::Object(options_document), loader)?;
        let document_hash = hash(&without_signature(&self.json), loader)?;
        let to_be_signed = format!("{options_hash}{document_hash}");

        let pem = match sign_with {
            Some(pem) if !is_blank(pem) => pem,
            _ => creator
                .private_key
                .as_deref()
                .unwrap_or(&creator.public_key),
        };
        let rsa = match openssl::rsa::Rsa::private_key_from_pem(pem.as_bytes()) {
            Ok(rsa) => rsa,
            Err(error) => {
                return Err(
                    if openssl::rsa::Rsa::public_key_from_pem(pem.as_bytes()).is_ok() {
                        SignError::NoPrivateKey
                    } else {
                        SignError::Openssl(error)
                    },
                );
            }
        };
        let key: PKey<Private> = PKey::from_rsa(rsa)?;
        let mut signer = Signer::new(MessageDigest::sha256(), &key)?;
        signer.update(to_be_signed.as_bytes())?;
        let signature = base64::strict_encode64(&signer.sign_to_vec()?);

        options.insert("signatureValue".to_owned(), Value::String(signature));

        let mut context_with_security = to_array(self.json.get("@context"));
        context_with_security.push(Value::String(SIGNATURE_CONTEXT.to_owned()));
        uniq(&mut context_with_security);
        let context = if context_with_security.len() == 1 {
            context_with_security.swap_remove(0)
        } else {
            Value::Array(context_with_security)
        };

        let mut signed = self.json.clone();
        let object = signed
            .as_object_mut()
            .expect("a signable payload is a Hash");
        object.insert("signature".to_owned(), Value::Object(options));
        object.insert("@context".to_owned(), context);
        Ok(signed)
    }
}

/// How long a signature made by `sign!` stays valid (`expires_in: 2.days`).
pub const EXPIRES_IN_SECONDS: i64 = 2 * 24 * 60 * 60;

/// `expires_in.from_now.utc.iso8601`, taking `created` as now.
fn expires_for(created: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(created)
        .map(|created| created.with_timezone(&chrono::Utc))
        .unwrap_or_else(|_| chrono::Utc::now())
        .checked_add_signed(chrono::TimeDelta::seconds(EXPIRES_IN_SECONDS))
        .map(|expires| crate::vendor::ruby_datetime::naive_time_iso8601(expires.naive_utc()))
        .unwrap_or_default()
}

/// `signature_options['expires']&.to_datetime&.past?`; a value that cannot be read as a time
/// makes upstream raise, which is a refusal here.
fn expired(options: &Map<String, Value>, now: f64) -> bool {
    match options.get("expires") {
        None | Some(Value::Null) => false,
        Some(Value::String(expires)) => match crate::vendor::ruby_date::to_datetime(expires) {
            Ok(None) => false,
            Ok(Some(expires)) => {
                (expires.timestamp() as f64) + f64::from(expires.timestamp_subsec_nanos()) / 1e9
                    < now
            }
            Err(_) => true,
        },
        Some(_) => true,
    }
}

pub fn hash(json: &Value, loader: &dyn DocumentLoader) -> Result<String, JsonLdError> {
    let canonical = crate::app::helpers::json_ld_helper::canonicalize(json, loader)?;
    Ok(crate::vendor::sha256_hex(canonical))
}

fn without_signature(json: &Value) -> Value {
    let mut copy = json.clone();
    if let Some(object) = copy.as_object_mut() {
        object.shift_remove("signature");
    }
    copy
}

fn to_array(value: Option<&Value>) -> Vec<Value> {
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Object(pairs)) => pairs
            .iter()
            .map(|(key, value)| Value::Array(vec![Value::String(key.clone()), value.clone()]))
            .collect(),
        Some(other) => vec![other.clone()],
    }
}

fn uniq(items: &mut Vec<Value>) {
    let mut seen: Vec<Value> = Vec::new();
    items.retain(|item| {
        if seen.contains(item) {
            false
        } else {
            seen.push(item.clone());
            true
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn array_coerces_the_way_ruby_does() {
        assert_eq!(to_array(None), Vec::<Value>::new());
        assert_eq!(to_array(Some(&Value::Null)), Vec::<Value>::new());
        assert_eq!(to_array(Some(&json!("a"))), vec![json!("a")]);
        assert_eq!(
            to_array(Some(&json!(["a", "b"]))),
            vec![json!("a"), json!("b")]
        );
        assert_eq!(to_array(Some(&json!({"a": 1}))), vec![json!(["a", 1])]);
    }

    #[test]
    fn uniq_keeps_the_first_occurrence() {
        let mut items = vec![json!("a"), json!("b"), json!("a")];
        uniq(&mut items);
        assert_eq!(items, vec![json!("a"), json!("b")]);
    }

    #[test]
    fn usable_is_neither_revoked_nor_expired() {
        let key = |revoked, expires_at| KeyMaterial {
            actor_id: 1,
            public_key: String::new(),
            private_key: None,
            revoked,
            expires_at,
            key_type: crate::models::keypair::TYPE_RSA,
        };
        assert!(key(false, None).usable(10.0));
        assert!(!key(true, None).usable(10.0));
        assert!(!key(false, Some(9.0)).usable(10.0));
        assert!(key(false, Some(10.0)).usable(10.0));
    }
}
