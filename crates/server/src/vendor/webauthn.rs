use openssl::bn::BigNum;
use openssl::ec::{EcGroup, EcKey, EcPoint};
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::{PKey, Public};
use openssl::rsa::{Padding, Rsa};
use openssl::sha::sha256;
use openssl::sign::{RsaPssSaltlen, Verifier};

pub const TYPE_GET: &str = "webauthn.get";
pub const TYPE_CREATE: &str = "webauthn.create";

pub const FLAG_USER_PRESENT: u8 = 0x01;
pub const FLAG_USER_VERIFIED: u8 = 0x04;
pub const FLAG_ATTESTED_CREDENTIAL: u8 = 0x40;
pub const FLAG_EXTENSION_DATA: u8 = 0x80;

pub const AUTHENTICATOR_DATA_MIN: usize = 37;

pub const ALG_ES256: i64 = -7;
pub const ALG_EDDSA: i64 = -8;
pub const ALG_PS256: i64 = -37;
pub const ALG_RS256: i64 = -257;

pub fn rp_id(web_domain: &str) -> String {
    if let Some(rest) = web_domain.strip_prefix('[') {
        return rest
            .split_once(']')
            .map(|(host, _)| host.to_owned())
            .unwrap_or_else(|| web_domain.to_owned());
    }
    match web_domain.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|character| character.is_ascii_digit()) => {
            host.to_owned()
        }
        _ => web_domain.to_owned(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    ClientData,
    Type,
    Challenge,
    Origin,
    AuthenticatorData,
    RpId,
    UserPresence,
    UserVerified,
    PublicKey,
    Signature,
    SignCount,
    Attestation,
    CredentialId,
    TokenBinding,
}

#[derive(Debug, Clone, PartialEq)]
enum Cbor {
    Unsigned(u64),
    Negative(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    Other,
}

fn read_head(bytes: &[u8], index: &mut usize) -> Option<(u8, u64)> {
    let initial = *bytes.get(*index)?;
    *index += 1;
    let major = initial >> 5;
    let extra = initial & 0x1f;
    let value = match extra {
        0..=23 => u64::from(extra),
        24 => {
            let value = u64::from(*bytes.get(*index)?);
            *index += 1;
            value
        }
        25 => {
            let slice = bytes.get(*index..*index + 2)?;
            *index += 2;
            u64::from(u16::from_be_bytes([slice[0], slice[1]]))
        }
        26 => {
            let slice = bytes.get(*index..*index + 4)?;
            *index += 4;
            u64::from(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
        }
        27 => {
            let slice = bytes.get(*index..*index + 8)?;
            *index += 8;
            u64::from_be_bytes([
                slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
            ])
        }
        _ => return None,
    };
    Some((major, value))
}

fn parse(bytes: &[u8], index: &mut usize) -> Option<Cbor> {
    let (major, value) = read_head(bytes, index)?;
    Some(match major {
        0 => Cbor::Unsigned(value),
        1 => Cbor::Negative(-1 - i64::try_from(value).ok()?),
        2 => {
            let length = usize::try_from(value).ok()?;
            let slice = bytes.get(*index..*index + length)?;
            *index += length;
            Cbor::Bytes(slice.to_vec())
        }
        3 => {
            let length = usize::try_from(value).ok()?;
            let slice = bytes.get(*index..*index + length)?;
            *index += length;
            Cbor::Text(String::from_utf8(slice.to_vec()).ok()?)
        }
        4 => {
            let length = usize::try_from(value).ok()?;
            let mut items = Vec::with_capacity(length);
            for _ in 0..length {
                items.push(parse(bytes, index)?);
            }
            Cbor::Array(items)
        }
        5 => {
            let length = usize::try_from(value).ok()?;
            let mut entries = Vec::with_capacity(length);
            for _ in 0..length {
                let key = parse(bytes, index)?;
                let item = parse(bytes, index)?;
                entries.push((key, item));
            }
            Cbor::Map(entries)
        }
        _ => Cbor::Other,
    })
}

fn label(entries: &[(Cbor, Cbor)], wanted: i64) -> Option<&Cbor> {
    entries
        .iter()
        .find(|(key, _)| match key {
            Cbor::Unsigned(value) => i64::try_from(*value).ok() == Some(wanted),
            Cbor::Negative(value) => *value == wanted,
            _ => false,
        })
        .map(|(_, value)| value)
}

fn integer(value: &Cbor) -> Option<i64> {
    match value {
        Cbor::Unsigned(value) => i64::try_from(*value).ok(),
        Cbor::Negative(value) => Some(*value),
        _ => None,
    }
}

fn bytes(value: &Cbor) -> Option<&[u8]> {
    match value {
        Cbor::Bytes(value) => Some(value),
        _ => None,
    }
}

pub fn deserialize_public_key(cose: &[u8]) -> Result<(PKey<Public>, i64), Error> {
    let mut index = 0;
    let Some(Cbor::Map(entries)) = parse(cose, &mut index) else {
        return Err(Error::PublicKey);
    };
    let algorithm = label(&entries, 3)
        .and_then(integer)
        .ok_or(Error::PublicKey)?;

    let key = match algorithm {
        ALG_ES256 => {
            let x = label(&entries, -2)
                .and_then(bytes)
                .ok_or(Error::PublicKey)?;
            let y = label(&entries, -3)
                .and_then(bytes)
                .ok_or(Error::PublicKey)?;
            let group =
                EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).map_err(|_| Error::PublicKey)?;
            let x = BigNum::from_slice(x).map_err(|_| Error::PublicKey)?;
            let y = BigNum::from_slice(y).map_err(|_| Error::PublicKey)?;
            let mut context = openssl::bn::BigNumContext::new().map_err(|_| Error::PublicKey)?;
            let mut point = EcPoint::new(&group).map_err(|_| Error::PublicKey)?;
            point
                .set_affine_coordinates_gfp(&group, &x, &y, &mut context)
                .map_err(|_| Error::PublicKey)?;
            let ec = EcKey::from_public_key(&group, &point).map_err(|_| Error::PublicKey)?;
            PKey::from_ec_key(ec).map_err(|_| Error::PublicKey)?
        }
        ALG_PS256 | ALG_RS256 => {
            let n = label(&entries, -1)
                .and_then(bytes)
                .ok_or(Error::PublicKey)?;
            let e = label(&entries, -2)
                .and_then(bytes)
                .ok_or(Error::PublicKey)?;
            let n = BigNum::from_slice(n).map_err(|_| Error::PublicKey)?;
            let e = BigNum::from_slice(e).map_err(|_| Error::PublicKey)?;
            let rsa = Rsa::from_public_components(n, e).map_err(|_| Error::PublicKey)?;
            PKey::from_rsa(rsa).map_err(|_| Error::PublicKey)?
        }
        ALG_EDDSA => {
            let x = label(&entries, -2)
                .and_then(bytes)
                .ok_or(Error::PublicKey)?;
            PKey::public_key_from_raw_bytes(x, openssl::pkey::Id::ED25519)
                .map_err(|_| Error::PublicKey)?
        }
        _ => return Err(Error::PublicKey),
    };

    Ok((key, algorithm))
}

pub struct AuthenticatorData<'a> {
    pub rp_id_hash: &'a [u8],
    pub flags: u8,
    pub sign_count: u32,
}

pub fn parse_authenticator_data(data: &[u8]) -> Result<AuthenticatorData<'_>, Error> {
    if data.len() < AUTHENTICATOR_DATA_MIN {
        return Err(Error::AuthenticatorData);
    }
    Ok(AuthenticatorData {
        rp_id_hash: &data[0..32],
        flags: data[32],
        sign_count: u32::from_be_bytes([data[33], data[34], data[35], data[36]]),
    })
}

pub fn valid_sign_count(authenticator: u32, stored: i64) -> bool {
    let stored = stored.max(0);
    if authenticator != 0 || stored != 0 {
        i64::from(authenticator) > stored
    } else {
        true
    }
}

pub struct Assertion<'a> {
    pub client_data_json: &'a [u8],
    pub authenticator_data: &'a [u8],
    pub signature: &'a [u8],
}

pub struct Expectations<'a> {
    pub challenge: &'a str,
    pub origins: &'a [String],
    pub rp_id: &'a str,
    pub sign_count: i64,
    pub user_verification: bool,
}

pub fn verify(
    assertion: &Assertion<'_>,
    public_key_cose: &[u8],
    expectations: &Expectations<'_>,
) -> Result<u32, Error> {
    let client_data: serde_json::Value =
        serde_json::from_slice(assertion.client_data_json).map_err(|_| Error::ClientData)?;

    if client_data.get("type").and_then(serde_json::Value::as_str) != Some(TYPE_GET) {
        return Err(Error::Type);
    }

    let challenge = client_data
        .get("challenge")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::Challenge)?;
    if !constant_time_eq(challenge.as_bytes(), expectations.challenge.as_bytes()) {
        return Err(Error::Challenge);
    }

    let origin = client_data
        .get("origin")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::Origin)?;
    if !expectations.origins.iter().any(|allowed| allowed == origin) {
        return Err(Error::Origin);
    }

    let authenticator = parse_authenticator_data(assertion.authenticator_data)?;

    if authenticator.rp_id_hash != sha256(expectations.rp_id.as_bytes()) {
        return Err(Error::RpId);
    }

    if authenticator.flags & FLAG_USER_PRESENT == 0 {
        return Err(Error::UserPresence);
    }

    if expectations.user_verification && authenticator.flags & FLAG_USER_VERIFIED == 0 {
        return Err(Error::UserVerified);
    }

    let (public_key, algorithm) = deserialize_public_key(public_key_cose)?;

    let mut signed = assertion.authenticator_data.to_vec();
    signed.extend_from_slice(&sha256(assertion.client_data_json));

    let valid = verify_signature(&public_key, algorithm, &signed, assertion.signature)?;

    if !valid {
        return Err(Error::Signature);
    }

    if !valid_sign_count(authenticator.sign_count, expectations.sign_count) {
        return Err(Error::SignCount);
    }

    Ok(authenticator.sign_count)
}

fn verify_signature(
    public_key: &PKey<Public>,
    algorithm: i64,
    signed: &[u8],
    signature: &[u8],
) -> Result<bool, Error> {
    if algorithm == ALG_EDDSA {
        let mut verifier =
            Verifier::new_without_digest(public_key).map_err(|_| Error::Signature)?;
        verifier
            .verify_oneshot(signature, signed)
            .map_err(|_| Error::Signature)
    } else {
        let mut verifier =
            Verifier::new(MessageDigest::sha256(), public_key).map_err(|_| Error::Signature)?;
        if algorithm == ALG_PS256 {
            verifier
                .set_rsa_padding(Padding::PKCS1_PSS)
                .map_err(|_| Error::Signature)?;
            verifier
                .set_rsa_pss_saltlen(RsaPssSaltlen::DIGEST_LENGTH)
                .map_err(|_| Error::Signature)?;
        }
        verifier.update(signed).map_err(|_| Error::Signature)?;
        verifier.verify(signature).map_err(|_| Error::Signature)
    }
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && openssl::memcmp::eq(left, right)
}

pub const TYPE_PUBLIC_KEY: &str = "public-key";

pub const CHALLENGE_LENGTH: usize = 32;

pub const CREDENTIAL_OPTIONS_TIMEOUT: i64 = 120_000;

pub struct CreationOptions {
    pub challenge: String,
    pub user_name: String,
    pub user_id: String,
    pub exclude: Vec<String>,
}

impl CreationOptions {
    pub fn as_json(&self) -> serde_json::Value {
        serde_json::json!({
            "challenge": self.challenge,
            "timeout": CREDENTIAL_OPTIONS_TIMEOUT,
            "extensions": {},
            "rp": { "name": "Mastodon" },
            "user": {
                "name": self.user_name,
                "id": self.user_id,
                "displayName": self.user_name,
            },
            "pubKeyCredParams": [
                { "type": TYPE_PUBLIC_KEY, "alg": ALG_ES256 },
                { "type": TYPE_PUBLIC_KEY, "alg": ALG_PS256 },
                { "type": TYPE_PUBLIC_KEY, "alg": ALG_RS256 },
            ],
            "authenticatorSelection": { "userVerification": "discouraged" },
            "excludeCredentials": self.exclude.iter().map(|id| serde_json::json!({
                "type": TYPE_PUBLIC_KEY,
                "id": id,
            })).collect::<Vec<_>>(),
        })
    }
}

pub fn options_for_create(user_name: &str, user_id: &str, exclude: Vec<String>) -> CreationOptions {
    let mut challenge = [0_u8; CHALLENGE_LENGTH];
    openssl::rand::rand_bytes(&mut challenge).expect("random bytes");
    CreationOptions {
        challenge: crate::vendor::base64::urlsafe_encode64(&challenge, false),
        user_name: user_name.to_owned(),
        user_id: user_id.to_owned(),
        exclude,
    }
}

pub fn generate_user_id() -> String {
    let mut id = [0_u8; 64];
    openssl::rand::rand_bytes(&mut id).expect("random bytes");
    crate::vendor::base64::urlsafe_encode64(&id, false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    pub id: String,
    pub public_key: String,
    pub sign_count: u32,
}

pub fn verify_registration(
    credential: &serde_json::Value,
    expected_challenge: &str,
    allowed_origins: &[String],
    rp_id: &str,
) -> Result<Registration, Error> {
    if credential.get("type").and_then(serde_json::Value::as_str) != Some(TYPE_PUBLIC_KEY) {
        return Err(Error::Type);
    }
    let id = credential
        .get("id")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::CredentialId)?;
    let raw_id = credential
        .get("rawId")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::CredentialId)?;
    let decoded_id =
        crate::vendor::base64::urlsafe_decode64(id).map_err(|_| Error::CredentialId)?;
    let decoded_raw_id =
        crate::vendor::base64::urlsafe_decode64(raw_id).map_err(|_| Error::CredentialId)?;
    if decoded_id != decoded_raw_id {
        return Err(Error::CredentialId);
    }
    let response = credential.get("response").ok_or(Error::Attestation)?;
    let client_data = response
        .get("clientDataJSON")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::ClientData)
        .and_then(|value| {
            crate::vendor::base64::urlsafe_decode64(value).map_err(|_| Error::ClientData)
        })?;
    let client_json: serde_json::Value =
        serde_json::from_slice(&client_data).map_err(|_| Error::ClientData)?;
    if client_json.get("type").and_then(serde_json::Value::as_str) != Some(TYPE_CREATE) {
        return Err(Error::Type);
    }
    let challenge = client_json
        .get("challenge")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::Challenge)?;
    let challenge =
        crate::vendor::base64::urlsafe_decode64(challenge).map_err(|_| Error::Challenge)?;
    let expected = crate::vendor::base64::urlsafe_decode64(expected_challenge)
        .map_err(|_| Error::Challenge)?;
    if !constant_time_eq(&challenge, &expected) {
        return Err(Error::Challenge);
    }
    let origin = client_json
        .get("origin")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::Origin)?;
    if !allowed_origins.iter().any(|allowed| allowed == origin) {
        return Err(Error::Origin);
    }
    if let Some(token_binding) = client_json.get("tokenBinding") {
        let valid = token_binding
            .get("status")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|status| matches!(status, "present" | "supported" | "not-supported"));
        if !valid {
            return Err(Error::TokenBinding);
        }
    }
    let attestation = response
        .get("attestationObject")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::Attestation)
        .and_then(|value| {
            crate::vendor::base64::urlsafe_decode64(value).map_err(|_| Error::Attestation)
        })?;
    let mut object_index = 0;
    let object = parse(&attestation, &mut object_index).ok_or(Error::Attestation)?;
    if object_index != attestation.len() {
        return Err(Error::Attestation);
    }
    let Cbor::Map(object) = object else {
        return Err(Error::Attestation);
    };
    let auth_data = text_label(&object, "authData")
        .and_then(bytes)
        .ok_or(Error::AuthenticatorData)?;
    let format = text_label(&object, "fmt")
        .and_then(text_value)
        .ok_or(Error::Attestation)?;
    let statement = text_label(&object, "attStmt").ok_or(Error::Attestation)?;
    if format != "none" || !matches!(statement, Cbor::Map(entries) if entries.is_empty()) {
        return Err(Error::Attestation);
    }
    if auth_data.len() < AUTHENTICATOR_DATA_MIN + 18 {
        return Err(Error::AuthenticatorData);
    }
    let authenticator = parse_authenticator_data(auth_data)?;
    if authenticator.rp_id_hash != sha256(rp_id.as_bytes()) {
        return Err(Error::RpId);
    }
    if authenticator.flags & FLAG_USER_PRESENT == 0 {
        return Err(Error::UserPresence);
    }
    if authenticator.flags & FLAG_ATTESTED_CREDENTIAL == 0 {
        return Err(Error::Attestation);
    }
    let credential_start = AUTHENTICATOR_DATA_MIN + 16;
    let id_length =
        u16::from_be_bytes([auth_data[credential_start], auth_data[credential_start + 1]]) as usize;
    let id_start = credential_start + 2;
    let credential_id = auth_data
        .get(id_start..id_start + id_length)
        .ok_or(Error::CredentialId)?;
    if credential_id != decoded_id {
        return Err(Error::CredentialId);
    }
    let public_key_start = id_start + id_length;
    let mut public_key_end = public_key_start;
    parse(auth_data, &mut public_key_end).ok_or(Error::PublicKey)?;
    let public_key = auth_data
        .get(public_key_start..public_key_end)
        .ok_or(Error::PublicKey)?;
    let (_, algorithm) = deserialize_public_key(public_key)?;
    if !matches!(algorithm, ALG_ES256 | ALG_PS256 | ALG_RS256) {
        return Err(Error::PublicKey);
    }
    if authenticator.flags & FLAG_EXTENSION_DATA != 0 {
        parse(auth_data, &mut public_key_end).ok_or(Error::AuthenticatorData)?;
    }
    if public_key_end != auth_data.len() {
        return Err(Error::AuthenticatorData);
    }
    Ok(Registration {
        id: id.to_owned(),
        public_key: crate::vendor::base64::urlsafe_encode64(public_key, false),
        sign_count: authenticator.sign_count,
    })
}

fn text_label<'a>(entries: &'a [(Cbor, Cbor)], wanted: &str) -> Option<&'a Cbor> {
    entries
        .iter()
        .find(|(key, _)| matches!(key, Cbor::Text(value) if value == wanted))
        .map(|(_, value)| value)
}

fn text_value(value: &Cbor) -> Option<&str> {
    match value {
        Cbor::Text(value) => Some(value),
        _ => None,
    }
}

pub struct RequestOptions {
    pub challenge: String,
    pub timeout: i64,
    pub allow: Vec<String>,
    pub rp_id: Option<String>,
    pub user_verification: Option<String>,
}

impl RequestOptions {
    pub fn as_json(&self) -> serde_json::Value {
        let mut options = serde_json::Map::new();
        options.insert(
            "challenge".to_owned(),
            serde_json::Value::String(self.challenge.clone()),
        );
        options.insert("timeout".to_owned(), serde_json::Value::from(self.timeout));
        options.insert(
            "extensions".to_owned(),
            serde_json::Value::Object(serde_json::Map::new()),
        );
        options.insert(
            "allowCredentials".to_owned(),
            serde_json::Value::Array(
                self.allow
                    .iter()
                    .map(|id| serde_json::json!({ "type": TYPE_PUBLIC_KEY, "id": id }))
                    .collect(),
            ),
        );
        if let Some(rp_id) = &self.rp_id {
            options.insert("rpId".to_owned(), serde_json::Value::String(rp_id.clone()));
        }
        if let Some(user_verification) = &self.user_verification {
            options.insert(
                "userVerification".to_owned(),
                serde_json::Value::String(user_verification.clone()),
            );
        }
        serde_json::Value::Object(options)
    }
}

pub fn options_for_get(allow: Vec<String>, user_verification: Option<&str>) -> RequestOptions {
    let mut challenge = [0_u8; CHALLENGE_LENGTH];
    openssl::rand::rand_bytes(&mut challenge).expect("random bytes");
    RequestOptions {
        challenge: crate::vendor::base64::urlsafe_encode64(&challenge, false),
        timeout: CREDENTIAL_OPTIONS_TIMEOUT,
        allow,
        rp_id: None,
        user_verification: user_verification.map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::sign::Signer;

    #[test]
    fn registration_options_and_fake_client_attestation_match_webauthn_ruby() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/webauthn_registration.json"
        ))
        .unwrap();
        let options = CreationOptions {
            challenge: fixture["challenge"].as_str().unwrap().to_owned(),
            user_name: "alice".to_owned(),
            user_id: "user-id".to_owned(),
            exclude: vec!["existing-id".to_owned()],
        };
        assert_eq!(options.as_json(), fixture["options"]);
        let origins = vec!["https://social.example".to_owned()];
        let registration = verify_registration(
            &fixture["credential"],
            fixture["challenge"].as_str().unwrap(),
            &origins,
            "social.example",
        )
        .unwrap();
        assert_eq!(registration.id, fixture["id"]);
        assert_eq!(registration.public_key, fixture["public_key"]);
        assert_eq!(registration.sign_count.to_string(), fixture["sign_count"]);

        let mut substituted = fixture["credential"].clone();
        substituted["id"] = serde_json::Value::String("AA".to_owned());
        assert_eq!(
            verify_registration(
                &substituted,
                fixture["challenge"].as_str().unwrap(),
                &origins,
                "social.example",
            ),
            Err(Error::CredentialId)
        );
    }

    fn cose_es256(x: &[u8], y: &[u8]) -> Vec<u8> {
        let mut out = vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20];
        out.extend_from_slice(x);
        out.extend_from_slice(&[0x22, 0x58, 0x20]);
        out.extend_from_slice(y);
        out
    }

    fn authenticator_data(rp_id: &str, flags: u8, sign_count: u32) -> Vec<u8> {
        let mut data = sha256(rp_id.as_bytes()).to_vec();
        data.push(flags);
        data.extend_from_slice(&sign_count.to_be_bytes());
        data
    }

    #[test]
    fn a_real_es256_assertion_verifies_and_the_guards_reject() {
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
        let key = EcKey::generate(&group).unwrap();
        let mut context = openssl::bn::BigNumContext::new().unwrap();
        let mut x = BigNum::new().unwrap();
        let mut y = BigNum::new().unwrap();
        key.public_key()
            .affine_coordinates_gfp(&group, &mut x, &mut y, &mut context)
            .unwrap();
        let pad = |value: BigNum| {
            let mut bytes = vec![0_u8; 32];
            let raw = value.to_vec();
            bytes[32 - raw.len()..].copy_from_slice(&raw);
            bytes
        };
        let cose = cose_es256(&pad(x), &pad(y));

        let client_data = serde_json::json!({
            "type": "webauthn.get",
            "challenge": "Y2hhbGxlbmdl",
            "origin": "https://example.test",
        })
        .to_string();
        let data = authenticator_data("example.test", FLAG_USER_PRESENT | FLAG_USER_VERIFIED, 5);

        let mut signed = data.clone();
        signed.extend_from_slice(&sha256(client_data.as_bytes()));
        let pkey = PKey::from_ec_key(key).unwrap();
        let mut signer = openssl::sign::Signer::new(MessageDigest::sha256(), &pkey).unwrap();
        signer.update(&signed).unwrap();
        let signature = signer.sign_to_vec().unwrap();

        let assertion = Assertion {
            client_data_json: client_data.as_bytes(),
            authenticator_data: &data,
            signature: &signature,
        };
        let origins = vec!["https://example.test".to_owned()];
        let expectations = Expectations {
            challenge: "Y2hhbGxlbmdl",
            origins: &origins,
            rp_id: "example.test",
            sign_count: 4,
            user_verification: true,
        };

        assert_eq!(verify(&assertion, &cose, &expectations), Ok(5));

        assert_eq!(
            verify(
                &assertion,
                &cose,
                &Expectations {
                    challenge: "b3RoZXI",
                    ..Expectations {
                        origins: &origins,
                        ..expectations
                    }
                }
            ),
            Err(Error::Challenge)
        );
        assert_eq!(
            verify(
                &assertion,
                &cose,
                &Expectations {
                    rp_id: "other.test",
                    origins: &origins,
                    ..expectations
                }
            ),
            Err(Error::RpId)
        );
        assert_eq!(
            verify(
                &assertion,
                &cose,
                &Expectations {
                    sign_count: 5,
                    origins: &origins,
                    ..expectations
                }
            ),
            Err(Error::SignCount)
        );

        assert!(valid_sign_count(0, 0));
        assert!(!valid_sign_count(0, 3));
        assert!(valid_sign_count(4, 3));
    }

    #[test]
    fn ps256_uses_pss_padding_and_digest_length_salt() {
        let rsa = Rsa::generate(2048).unwrap();
        let private_key = PKey::from_rsa(rsa).unwrap();
        let public_key =
            PKey::public_key_from_pem(&private_key.public_key_to_pem().unwrap()).unwrap();
        let signed = b"authenticator data and client hash";
        let mut signer = Signer::new(MessageDigest::sha256(), &private_key).unwrap();
        signer.set_rsa_padding(Padding::PKCS1_PSS).unwrap();
        signer
            .set_rsa_pss_saltlen(RsaPssSaltlen::DIGEST_LENGTH)
            .unwrap();
        signer.update(signed).unwrap();
        let signature = signer.sign_to_vec().unwrap();
        assert!(verify_signature(&public_key, ALG_PS256, signed, &signature).unwrap());
        assert!(!verify_signature(&public_key, ALG_RS256, signed, &signature).unwrap());
    }
}
