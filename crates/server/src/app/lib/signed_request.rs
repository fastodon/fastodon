use crate::vendor::ruby_string::is_blank;
use std::collections::{BTreeMap, HashMap};

use indexmap::IndexMap;

use crate::app::lib::signature_parser::{self, ParsingError};
use crate::vendor::base64;
use crate::vendor::linzer::{self, ComponentName};
use crate::vendor::ruby_coerce;
use crate::vendor::ruby_string;
use crate::vendor::starry::{self, Member, Value};

use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Verifier;
use sha2::{Digest, Sha256};

pub const EXPIRATION_WINDOW_LIMIT: i64 = 12 * 60 * 60;
pub const CLOCK_SKEW_MARGIN: i64 = 60 * 60;

pub const REQUIRED_PARAMETERS: [&str; 2] = ["keyId", "signature"];

pub const REQUEST_TARGET: &str = "(request-target)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureVerificationError(pub String);

fn err<T>(message: impl Into<String>) -> Result<T, SignatureVerificationError> {
    Err(SignatureVerificationError(message.into()))
}

pub struct SignatureRequest<'a> {
    pub method: &'a str,
    pub original_fullpath: &'a str,
    pub path: &'a str,
    pub headers: &'a HashMap<String, String>,
    pub body: &'a [u8],
}

impl SignatureRequest<'_> {
    fn is_get(&self) -> bool {
        self.method == "GET"
    }

    fn is_post(&self) -> bool {
        self.method == "POST"
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

pub fn action_dispatch_headers(env: &HashMap<String, String>) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    for (key, value) in env {
        let name = match key.strip_prefix("HTTP_") {
            Some(rest) => to_header_name(&rest.replace('_', "-")),
            None => match key.as_str() {
                "CONTENT_TYPE" => "Content-Type".to_string(),
                "CONTENT_LENGTH" => "Content-Length".to_string(),
                _ => continue,
            },
        };
        headers.insert(name, value.clone());
    }
    headers
}

fn ruby_ascii_split(s: &str) -> Vec<String> {
    s.split([' ', '\t', '\n', '\r', '\x0c', '\x0b'])
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn signature_params(
    raw_signature: &str,
) -> Result<BTreeMap<String, String>, SignatureVerificationError> {
    signature_parser::parse(raw_signature).map_err(|e| match e {
        ParsingError::DuplicateKey(_) => {
            SignatureVerificationError("Error parsing signature with duplicate keys".to_string())
        }
        ParsingError::Malformed => {
            SignatureVerificationError("Error parsing signature parameters".to_string())
        }
    })
}

pub fn key_id(params: &BTreeMap<String, String>) -> Option<&str> {
    params.get("keyId").map(String::as_str)
}

pub fn signature_algorithm(params: &BTreeMap<String, String>) -> &str {
    match params.get("algorithm") {
        Some(v) => v,
        None => "hs2019",
    }
}

pub fn algorithm_supported(params: &BTreeMap<String, String>) -> bool {
    matches!(signature_algorithm(params), "rsa-sha256" | "hs2019")
}

pub fn missing_signature_parameters(
    params: &BTreeMap<String, String>,
) -> Option<[&'static str; 2]> {
    if REQUIRED_PARAMETERS
        .iter()
        .any(|p| crate::vendor::ruby_string::is_nil_or_blank(params.get(*p).map(String::as_str)))
    {
        Some(REQUIRED_PARAMETERS)
    } else {
        None
    }
}

pub fn signed_headers(params: &BTreeMap<String, String>) -> Vec<String> {
    let default = if signature_algorithm(params) == "hs2019" {
        "(created)"
    } else {
        "date"
    };
    let raw = match params.get("headers") {
        Some(v) => v.as_str(),
        None => default,
    };
    ruby_ascii_split(&ruby_string::downcase(raw))
}

pub fn to_header_name(name: &str) -> String {
    let mut parts: Vec<&str> = name.split('-').collect();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    parts
        .into_iter()
        .map(capitalize)
        .collect::<Vec<_>>()
        .join("-")
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let mut out = ruby_string::upcase(&first.to_string());
            out.push_str(&ruby_string::downcase(chars.as_str()));
            out
        }
    }
}

pub fn build_signed_string(
    params: &BTreeMap<String, String>,
    request: &SignatureRequest<'_>,
    include_query_string: bool,
) -> Result<String, SignatureVerificationError> {
    let algorithm = signature_algorithm(params);
    let method = ruby_string::downcase(request.method);

    let mut lines = Vec::new();
    for header in signed_headers(params) {
        let line = match header.as_str() {
            REQUEST_TARGET => {
                let target = if include_query_string {
                    request.original_fullpath
                } else {
                    request.path
                };
                format!("{REQUEST_TARGET}: {method} {target}")
            }
            "(created)" => {
                if algorithm != "hs2019" {
                    return err("Invalid pseudo-header (created) for rsa-sha256");
                }
                if crate::vendor::ruby_string::is_nil_or_blank(
                    params.get("created").map(String::as_str),
                ) {
                    return err("Pseudo-header (created) used but corresponding argument missing");
                }
                format!("(created): {}", params["created"])
            }
            "(expires)" => {
                if algorithm != "hs2019" {
                    return err("Invalid pseudo-header (expires) for rsa-sha256");
                }
                if crate::vendor::ruby_string::is_nil_or_blank(
                    params.get("expires").map(String::as_str),
                ) {
                    return err("Pseudo-header (expires) used but corresponding argument missing");
                }
                format!("(expires): {}", params["expires"])
            }
            other => {
                let value = request.header(&to_header_name(other)).unwrap_or("");
                format!("{other}: {value}")
            }
        };
        lines.push(line);
    }
    Ok(lines.join("\n"))
}

pub fn verify_signature_strength(
    params: &BTreeMap<String, String>,
    request: &SignatureRequest<'_>,
) -> Result<(), SignatureVerificationError> {
    let headers = signed_headers(params);
    let has = |name: &str| headers.iter().any(|h| h == name);

    if !has("date") && !has("(created)") {
        return err("Mastodon requires the Date header or (created) pseudo-header to be signed");
    }
    if !has(REQUEST_TARGET) && !has("digest") {
        return err(
            "Mastodon requires the Digest header or (request-target) pseudo-header to be signed",
        );
    }
    if request.is_get() && !has("host") {
        return err("Mastodon requires the Host header to be signed when doing a GET request");
    }
    if request.is_post() && !has("digest") {
        return err("Mastodon requires the Digest header to be signed when doing a POST request");
    }
    Ok(())
}

fn body_digest(body: &[u8]) -> String {
    base64::strict_encode64(&Sha256::digest(body))
}

pub fn verify_body_digest(
    params: &BTreeMap<String, String>,
    request: &SignatureRequest<'_>,
) -> Result<(), SignatureVerificationError> {
    if !signed_headers(params).iter().any(|h| h == "digest") {
        return Ok(());
    }
    if !request.headers.contains_key("Digest") {
        return err("Digest header missing");
    }

    let header = request.header("Digest").unwrap_or_default();
    let digests: Vec<(String, Option<&str>)> = header
        .split(',')
        .map(|entry| {
            let mut it = entry.splitn(2, '=');
            let key = it.next().unwrap_or("");
            let value = it.next();
            (ruby_string::downcase(key), value)
        })
        .collect();

    let sha256 = digests.iter().find(|(k, _)| k == "sha-256");
    let Some((_, value)) = sha256 else {
        let offered = digests
            .iter()
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return err(format!(
            "Mastodon only supports SHA-256 in Digest header. Offered algorithms: {offered}"
        ));
    };

    let given = value.unwrap_or("");

    let computed = body_digest(request.body);
    if value.is_some() && computed == given {
        return Ok(());
    }

    match base64::strict_decode64(given.trim()) {
        Err(_) => err(format!(
            "Invalid Digest value. The provided Digest value is not a valid base64 string. Given digest: {given}"
        )),
        Ok(bytes) if bytes.len() != 32 => err(format!(
            "Invalid Digest value. The provided Digest value is not a SHA-256 digest. Given digest: {given}"
        )),
        Ok(_) => err(format!(
            "Invalid Digest value. Computed SHA-256 digest: {computed}; given: {given}"
        )),
    }
}

pub fn created_time(
    params: &BTreeMap<String, String>,
    request: &SignatureRequest<'_>,
    httpdate: impl Fn(&str) -> Option<i64>,
) -> Result<Option<i64>, SignatureVerificationError> {
    if signature_algorithm(params) == "hs2019"
        && !crate::vendor::ruby_string::is_nil_or_blank(params.get("created").map(String::as_str))
    {
        return Ok(Some(ruby_coerce::to_i(&params["created"])));
    }
    let date = request.header("Date");
    if !crate::vendor::ruby_string::is_nil_or_blank(date) {
        return match httpdate(date.unwrap()) {
            Some(t) => Ok(Some(t)),
            None => err("Invalid Date header: failed to parse date"),
        };
    }
    Ok(None)
}

pub fn created_time_httpdate(
    params: &BTreeMap<String, String>,
    request: &SignatureRequest<'_>,
) -> Result<Option<i64>, SignatureVerificationError> {
    created_time(params, request, |value| {
        httpdate::parse_http_date(value)
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|duration| i64::try_from(duration.as_secs()).ok())
    })
}

pub fn expires_time(params: &BTreeMap<String, String>) -> Option<i64> {
    if crate::vendor::ruby_string::is_nil_or_blank(params.get("expires").map(String::as_str)) {
        None
    } else {
        Some(ruby_coerce::to_i(&params["expires"]))
    }
}

pub fn matches_time_window(created: Option<i64>, expires: Option<i64>, now: i64) -> bool {
    let mut expires = expires;
    if let Some(c) = created {
        if expires.is_none() {
            expires = Some(c + 5 * 60);
        }
        expires = Some(expires.unwrap().min(c + EXPIRATION_WINDOW_LIMIT));
    }
    if let Some(c) = created {
        if c > now + CLOCK_SKEW_MARGIN {
            return false;
        }
    }
    if let Some(e) = expires {
        if now > e + CLOCK_SKEW_MARGIN {
            return false;
        }
    }
    true
}

fn required_to_sentence() -> String {
    format!("{} and {}", REQUIRED_PARAMETERS[0], REQUIRED_PARAMETERS[1])
}

pub fn verified(
    params: &BTreeMap<String, String>,
    request: &SignatureRequest<'_>,
    created: Option<i64>,
    expires: Option<i64>,
    now: i64,
    verify: impl Fn(&str) -> bool,
) -> Result<bool, SignatureVerificationError> {
    if missing_signature_parameters(params).is_some() {
        return err(format!(
            "Incompatible request signature. {} are required",
            required_to_sentence()
        ));
    }
    if !algorithm_supported(params) {
        return err("Unsupported signature algorithm (only rsa-sha256 and hs2019 are supported)");
    }
    if !matches_time_window(created, expires, now) {
        return err("Signed request date outside acceptable time window");
    }
    verify_signature_strength(params, request)?;
    verify_body_digest(params, request)?;

    let with_query = build_signed_string(params, request, true)?;
    if verify(&with_query) {
        return Ok(true);
    }
    let without_query = build_signed_string(params, request, false)?;
    Ok(verify(&without_query))
}

pub fn verified_with_public_key(
    params: &BTreeMap<String, String>,
    request: &SignatureRequest<'_>,
    public_key_pem: &str,
    now: i64,
) -> Result<bool, SignatureVerificationError> {
    let created = created_time_httpdate(params, request)?;
    let expires = expires_time(params);
    let signature = base64::decode64(params.get("signature").map(String::as_str).unwrap_or(""));
    let key = PKey::public_key_from_pem(public_key_pem.as_bytes()).ok();

    verified(params, request, created, expires, now, |signed_string| {
        let Some(key) = &key else {
            return false;
        };
        let Ok(mut verifier) = Verifier::new(MessageDigest::sha256(), key) else {
            return false;
        };
        verifier.update(signed_string.as_bytes()).is_ok()
            && verifier.verify(&signature).unwrap_or(false)
    })
}

pub const RFC9421_REQUIRED_PARAMETERS: [&str; 2] = ["keyid", "created"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureError {
    Verification(String),
    MalformedHeader(String),
}

impl SignatureError {
    pub fn message(&self) -> &str {
        match self {
            SignatureError::Verification(m) | SignatureError::MalformedHeader(m) => m,
        }
    }
}

fn verification_error<T>(message: impl Into<String>) -> Result<T, SignatureError> {
    Err(SignatureError::Verification(message.into()))
}

pub struct HttpMessageSignature {
    signature: linzer::Signature,
}

impl HttpMessageSignature {
    pub fn new(rack: &linzer::RackRequest) -> Result<Self, SignatureError> {
        let mut headers = IndexMap::new();
        headers.insert(
            "signature-input".to_string(),
            rack.env.get("HTTP_SIGNATURE_INPUT").cloned(),
        );
        headers.insert(
            "signature".to_string(),
            rack.env.get("HTTP_SIGNATURE").cloned(),
        );

        match linzer::Signature::build(&headers, None) {
            Ok(signature) => Ok(HttpMessageSignature { signature }),
            Err(e) => verification_error(format!("Invalid request signature. {}", e.0)),
        }
    }

    pub fn key_id(&self) -> Option<&Value> {
        self.signature.parameters.get("keyid")
    }

    pub fn key_id_str(&self) -> Option<&str> {
        match self.key_id() {
            Some(Value::String(s)) => Some(s),
            _ => None,
        }
    }

    pub fn missing_signature_parameters(&self) -> Option<[&'static str; 2]> {
        RFC9421_REQUIRED_PARAMETERS
            .iter()
            .any(|p| value_blank(self.signature.parameters.get(*p)))
            .then_some(RFC9421_REQUIRED_PARAMETERS)
    }

    pub fn algorithm_supported(&self) -> bool {
        true
    }

    pub fn signed_headers(&self) -> Vec<ComponentName> {
        self.signature
            .components()
            .into_iter()
            .filter(|c| c.starts_with_at() != Some(true))
            .collect()
    }

    fn signs_header(&self, name: &str) -> bool {
        self.signed_headers().iter().any(|h| match h {
            ComponentName::Value(Value::String(s)) => s == name,
            ComponentName::Serialized(s) => s == name,
            _ => false,
        })
    }

    pub fn verify_signature_strength(
        &self,
        rack: &linzer::RackRequest,
    ) -> Result<(), SignatureError> {
        if value_blank(self.signature.parameters.get("created")) {
            return verification_error("Mastodon requires the (created) parameter to be signed");
        }
        let components = self.signature.components();
        let has = |name: &str| {
            components
                .iter()
                .any(|c| matches!(c, ComponentName::Value(Value::String(s)) if s == name))
        };
        if !has("@method") || !has("@target-uri") {
            return verification_error(
                "Mastodon requires the @method and @target-uri derived components to be signed",
            );
        }
        if rack.env.get("REQUEST_METHOD").map(String::as_str) == Some("POST")
            && !self.signs_header("content-digest")
        {
            return verification_error(
                "Mastodon requires the Content-Digest header to be signed when doing a POST request",
            );
        }
        Ok(())
    }

    pub fn verify_body_digest(
        &self,
        rack: &linzer::RackRequest,
        body: &[u8],
    ) -> Result<(), SignatureError> {
        if !self.signs_header("content-digest") {
            return Ok(());
        }
        let message = linzer::Message::new(rack);
        let header = match message.header("content-digest") {
            Ok(Some(value)) => value,
            Ok(None) | Err(_) => return verification_error("Content-Digest header missing"),
        };

        let Ok(digests) = starry::parse_dictionary(&header) else {
            return Err(SignatureError::MalformedHeader(
                "Content-Digest could not be parsed. It does not contain a valid RFC8941 dictionary."
                    .to_string(),
            ));
        };

        let Some(member) = digests.get("sha-256") else {
            let offered: Vec<&str> = digests.keys().map(String::as_str).collect();
            return verification_error(format!(
                "Mastodon only supports SHA-256 in Content-Digest header. Offered algorithms: {}",
                offered.join(", ")
            ));
        };

        let received_digest = match member {
            Member::Item(item) => match &item.value {
                Value::ByteSequence(bytes) => base64::strict_encode64(bytes),
                Value::String(s) => base64::strict_encode64(s.as_bytes()),
                _ => {
                    return verification_error(
                        "Invalid Digest value. The Content-Digest sha-256 member is not a byte sequence.",
                    );
                }
            },
            _ => {
                return verification_error(
                    "Invalid Digest value. The Content-Digest sha-256 member is not a byte sequence.",
                );
            }
        };

        let computed = body_digest(body);
        if computed == received_digest {
            return Ok(());
        }
        verification_error(format!(
            "Invalid Digest value. Computed SHA-256 digest: {computed}; given: {received_digest}"
        ))
    }

    pub fn created_time(&self) -> Result<i64, SignatureError> {
        match self.signature.parameters.get("created") {
            None => Ok(0),
            Some(value) => match value_to_i(Some(value)) {
                Some(created) => Ok(created),
                None => verification_error("Invalid Date header: created is not a number"),
            },
        }
    }

    pub fn expires_time(&self) -> Result<Option<i64>, SignatureError> {
        if value_blank(self.signature.parameters.get("expires")) {
            return Ok(None);
        }
        match value_to_i(self.signature.parameters.get("expires")) {
            Some(expires) => Ok(Some(expires)),
            None => verification_error("Invalid Date header: expires is not a number"),
        }
    }

    /// `verified?(keypair)`: `Linzer.verify` with `keypair.linzer_public_key`, a
    /// `Linzer::VerifyError` reading as false.
    pub fn verified(
        &self,
        rack: &linzer::RackRequest,
        key: linzer::PublicKey<'_>,
        now: i64,
    ) -> bool {
        let message = linzer::Message::new(rack);
        linzer::verify(key, &message, &self.signature, now, None).is_ok()
    }

    pub fn signature_base(&self, rack: &linzer::RackRequest) -> Result<String, SignatureError> {
        let message = linzer::Message::new(rack);
        linzer::signature_base(
            &message,
            &self.signature.metadata,
            &self.signature.parameters,
        )
        .map_err(|e| SignatureError::Verification(e.0))
    }

    pub fn components(&self) -> Vec<ComponentName> {
        self.signature.components()
    }
}

fn value_blank(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(Value::Boolean(b)) => !*b,
        Some(Value::String(s)) => is_blank(s),
        Some(Value::Token(s)) => s.is_empty(),
        Some(Value::ByteSequence(bytes)) => bytes.is_empty(),
        Some(Value::Integer(_) | Value::Decimal(_)) => false,
    }
}

fn value_to_i(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Integer(n) => Some(*n),
        Value::Decimal(f) => Some(f.trunc() as i64),
        Value::String(s) => Some(ruby_coerce::to_i(s)),
        Value::ByteSequence(bytes) => Some(ruby_coerce::to_i(&String::from_utf8_lossy(bytes))),
        Value::Token(_) | Value::Boolean(_) => None,
    }
}

pub enum SignedRequest {
    Draft(Result<BTreeMap<String, String>, SignatureVerificationError>),
    HttpMessage(HttpMessageSignature),
}

impl SignedRequest {
    pub fn new(
        request: &SignatureRequest<'_>,
        rack: &linzer::RackRequest,
    ) -> Result<Self, SignatureError> {
        let signature_input = rack.env.get("HTTP_SIGNATURE_INPUT").map(String::as_str);
        if !crate::vendor::ruby_string::is_nil_or_blank(signature_input) {
            return Ok(SignedRequest::HttpMessage(HttpMessageSignature::new(rack)?));
        }
        let raw = request.header("Signature").unwrap_or("");
        Ok(SignedRequest::Draft(signature_params(raw)))
    }

    pub fn key_id(&self) -> Result<Option<&str>, SignatureError> {
        match self {
            SignedRequest::Draft(params) => match params {
                Err(e) => Err(SignatureError::Verification(e.0.clone())),
                Ok(params) => Ok(key_id(params)),
            },
            SignedRequest::HttpMessage(signature) => Ok(signature.key_id_str()),
        }
    }

    pub fn verified(
        &self,
        request: &SignatureRequest<'_>,
        rack: &linzer::RackRequest,
        public_key_pem: &str,
        key_type: i32,
        now: i64,
    ) -> Result<bool, SignatureError> {
        match self {
            // `keypair.keypair.public_key.verify(OpenSSL::Digest.new('SHA256'), ...)`: RSA only.
            SignedRequest::Draft(params) => match params {
                Err(e) => Err(SignatureError::Verification(e.0.clone())),
                Ok(params) => verified_with_public_key(params, request, public_key_pem, now)
                    .map_err(|e| SignatureError::Verification(e.0)),
            },
            SignedRequest::HttpMessage(signature) => {
                if signature.missing_signature_parameters().is_some() {
                    return verification_error(format!(
                        "Incompatible request signature. {} and {} are required",
                        RFC9421_REQUIRED_PARAMETERS[0], RFC9421_REQUIRED_PARAMETERS[1]
                    ));
                }
                if !signature.algorithm_supported() {
                    return verification_error(
                        "Unsupported signature algorithm (only rsa-sha256 and hs2019 are supported)",
                    );
                }
                let created = signature.created_time()?;
                let expires = signature.expires_time()?;
                if !matches_time_window(Some(created), expires, now) {
                    return verification_error(
                        "Signed request date outside acceptable time window",
                    );
                }
                signature.verify_signature_strength(rack)?;
                signature.verify_body_digest(rack, request.body)?;
                Ok(signature.verified(rack, linzer_public_key(public_key_pem, key_type), now))
            }
        }
    }
}

/// `Keypair#linzer_public_key`
pub fn linzer_public_key(public_key_pem: &str, key_type: i32) -> linzer::PublicKey<'_> {
    match key_type {
        crate::models::keypair::TYPE_ED25519 => linzer::PublicKey::Ed25519(public_key_pem),
        crate::models::keypair::TYPE_ML_DSA_44 => linzer::PublicKey::MlDsa44(public_key_pem),
        _ => linzer::PublicKey::RsaV15Sha256(public_key_pem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::rsa::Rsa;
    use openssl::sign::Signer;

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn headers(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn to_header_name_capitalizes_each_segment() {
        assert_eq!(to_header_name("content-type"), "Content-Type");
        assert_eq!(to_header_name("CONTENT-TYPE"), "Content-Type");
        assert_eq!(to_header_name("x-Foo-BAR"), "X-Foo-Bar");
        assert_eq!(to_header_name("a-"), "A");
        assert_eq!(to_header_name("-a"), "-A");
        assert_eq!(to_header_name("a--b"), "A--B");
        assert_eq!(to_header_name("digest"), "Digest");
    }

    #[test]
    fn signed_headers_defaults_and_splits() {
        assert_eq!(signed_headers(&params(&[])), vec!["(created)"]);
        assert_eq!(
            signed_headers(&params(&[("algorithm", "rsa-sha256")])),
            vec!["date"]
        );
        assert_eq!(
            signed_headers(&params(&[("headers", "(request-target) HOST  Date")])),
            vec!["(request-target)", "host", "date"]
        );
    }

    #[test]
    fn algorithm_defaults_to_hs2019_and_empty_is_kept() {
        assert_eq!(signature_algorithm(&params(&[])), "hs2019");
        assert_eq!(signature_algorithm(&params(&[("algorithm", "")])), "");
        assert!(!algorithm_supported(&params(&[("algorithm", "")])));
        assert!(algorithm_supported(&params(&[("algorithm", "rsa-sha256")])));
    }

    #[test]
    fn build_signed_string_query_variants() {
        let p = params(&[
            ("headers", "(request-target) host date"),
            ("keyId", "k"),
            ("signature", "s"),
        ]);
        let h = headers(&[("Host", "remote.example"), ("Date", "today")]);
        let req = SignatureRequest {
            method: "POST",
            original_fullpath: "/users/a/inbox?x=1",
            path: "/users/a/inbox",
            headers: &h,
            body: b"",
        };
        assert_eq!(
            build_signed_string(&p, &req, true).unwrap(),
            "(request-target): post /users/a/inbox?x=1\nhost: remote.example\ndate: today"
        );
        assert_eq!(
            build_signed_string(&p, &req, false).unwrap(),
            "(request-target): post /users/a/inbox\nhost: remote.example\ndate: today"
        );
    }

    #[test]
    fn created_pseudo_header_requires_hs2019() {
        let p = params(&[("algorithm", "rsa-sha256"), ("headers", "(created)")]);
        let h = headers(&[]);
        let req = SignatureRequest {
            method: "POST",
            original_fullpath: "/",
            path: "/",
            headers: &h,
            body: b"",
        };
        assert_eq!(
            build_signed_string(&p, &req, true),
            err("Invalid pseudo-header (created) for rsa-sha256")
        );
    }

    #[test]
    fn body_digest_missing_value_fails_closed_not_crashes() {
        let p = params(&[("headers", "digest")]);
        let h = headers(&[("Digest", "sha-256")]);
        let req = SignatureRequest {
            method: "POST",
            original_fullpath: "/",
            path: "/",
            headers: &h,
            body: b"body",
        };
        assert_eq!(
            verify_body_digest(&p, &req),
            err(
                "Invalid Digest value. The provided Digest value is not a SHA-256 digest. Given digest: "
            )
        );
    }

    #[test]
    fn body_digest_accepts_the_matching_digest() {
        let computed = body_digest(b"hello");
        let p = params(&[("headers", "digest")]);
        let h = headers(&[("Digest", &format!("SHA-256={computed}"))]);
        let req = SignatureRequest {
            method: "POST",
            original_fullpath: "/",
            path: "/",
            headers: &h,
            body: b"hello",
        };
        assert_eq!(verify_body_digest(&p, &req), Ok(()));
    }

    #[test]
    fn time_window_arithmetic() {
        assert!(!matches_time_window(Some(100_000), None, 0));
        assert!(matches_time_window(Some(CLOCK_SKEW_MARGIN), None, 0));
        assert!(!matches_time_window(None, Some(0), CLOCK_SKEW_MARGIN + 1));
        assert!(matches_time_window(None, Some(0), CLOCK_SKEW_MARGIN));
        assert!(matches_time_window(Some(0), None, 0));
        assert!(matches_time_window(None, None, 999_999));
    }

    #[test]
    fn verified_rejects_missing_parameters() {
        let p = params(&[("keyId", "k")]);
        let h = headers(&[]);
        let req = SignatureRequest {
            method: "POST",
            original_fullpath: "/",
            path: "/",
            headers: &h,
            body: b"",
        };
        assert_eq!(
            verified(&p, &req, None, None, 0, |_| true),
            err("Incompatible request signature. keyId and signature are required")
        );
    }

    #[test]
    fn production_rsa_verifier_accepts_a_matching_pem_key() {
        let rsa = Rsa::generate(2048).unwrap();
        let key = PKey::from_rsa(rsa).unwrap();
        let public_pem = String::from_utf8(key.public_key_to_pem().unwrap()).unwrap();
        let mut p = params(&[
            ("algorithm", "hs2019"),
            ("keyId", "https://remote.example/users/a#main-key"),
            ("created", "1000"),
            ("headers", "(request-target) host (created)"),
        ]);
        let h = headers(&[("Host", "local.example")]);
        let req = SignatureRequest {
            method: "GET",
            original_fullpath: "/users/a?x=1",
            path: "/users/a",
            headers: &h,
            body: b"",
        };
        let signed = build_signed_string(&p, &req, true).unwrap();
        let mut signer = Signer::new(MessageDigest::sha256(), &key).unwrap();
        signer.update(signed.as_bytes()).unwrap();
        p.insert(
            "signature".into(),
            base64::strict_encode64(&signer.sign_to_vec().unwrap()),
        );

        assert_eq!(
            verified_with_public_key(&p, &req, &public_pem, 1000),
            Ok(true)
        );
        assert_eq!(
            verified_with_public_key(&p, &req, &public_pem, 1000 + 300 + 3601),
            Err(SignatureVerificationError(
                "Signed request date outside acceptable time window".into()
            ))
        );
    }
}
