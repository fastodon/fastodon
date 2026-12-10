use crate::vendor::base64::urlsafe_encode64;
use openssl::bn::BigNumContext;
use openssl::derive::Deriver;
use openssl::ec::{EcGroup, EcKey, EcPoint, PointConversionForm};
use openssl::ecdsa::EcdsaSig;
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::PKey;
use openssl::sign::Signer;
use openssl::symm::{Cipher, Crypter, Mode};

pub const MAX_MESSAGE_BYTES: usize = 3_993;
pub const RECORD_SIZE: u32 = 4_096;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("message cannot be blank")]
    BlankMessage,
    #[error("p256dh cannot be blank")]
    BlankPublicKey,
    #[error("auth cannot be blank")]
    BlankAuth,
    #[error("message is too big")]
    MessageTooBig,
    #[error("invalid subscription key")]
    InvalidKey,
    #[error("encryption failed")]
    Encryption,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyPayload {
    pub ciphertext: Vec<u8>,
    pub salt: [u8; 16],
    pub server_public_key: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct VapidKey {
    key: EcKey<openssl::pkey::Private>,
    public_header: String,
}

impl VapidKey {
    pub fn from_keys(public_key: &str, private_key: &str) -> Result<Self, Error> {
        let public_bytes = decode_webpush64(public_key)?;
        let private_bytes = decode_webpush64(private_key)?;
        let group =
            EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).map_err(|_| Error::InvalidKey)?;
        let mut context = BigNumContext::new().map_err(|_| Error::InvalidKey)?;
        let public = EcPoint::from_bytes(&group, &public_bytes, &mut context)
            .map_err(|_| Error::InvalidKey)?;
        let private =
            openssl::bn::BigNum::from_slice(&private_bytes).map_err(|_| Error::InvalidKey)?;
        let key = EcKey::from_private_components(&group, &private, &public)
            .map_err(|_| Error::InvalidKey)?;
        key.check_key().map_err(|_| Error::InvalidKey)?;
        Ok(Self {
            key,
            public_header: urlsafe_encode64(&public_bytes, false),
        })
    }

    pub fn public_key_for_push_header(&self) -> &str {
        &self.public_header
    }

    pub fn encoded_json_web_token(
        &self,
        audience: &str,
        expires_at: i64,
        subject: &str,
    ) -> Result<String, Error> {
        let header = urlsafe_encode64(br#"{"typ":"JWT","alg":"ES256"}"#, false);
        let payload = serde_json::to_vec(&serde_json::json!({
            "aud": audience,
            "exp": expires_at,
            "sub": subject,
        }))
        .map_err(|_| Error::Encryption)?;
        let payload = urlsafe_encode64(&payload, false);
        let signing_input = format!("{header}.{payload}");
        use sha2::Digest;
        let digest = sha2::Sha256::digest(signing_input.as_bytes());
        let signature = EcdsaSig::sign(&digest, &self.key).map_err(|_| Error::Encryption)?;
        let mut raw = vec![0_u8; 64];
        let r = signature.r().to_vec();
        let s = signature.s().to_vec();
        if r.len() > 32 || s.len() > 32 {
            return Err(Error::Encryption);
        }
        raw[32 - r.len()..32].copy_from_slice(&r);
        raw[64 - s.len()..].copy_from_slice(&s);
        Ok(format!("{signing_input}.{}", urlsafe_encode64(&raw, false)))
    }

    pub fn legacy_authorization_header(
        &self,
        audience: &str,
        expires_at: i64,
        subject: &str,
    ) -> Result<String, Error> {
        Ok(format!(
            "WebPush {}",
            self.encoded_json_web_token(audience, expires_at, subject)?
        ))
    }

    pub fn standard_authorization_header(
        &self,
        audience: &str,
        expires_at: i64,
        subject: &str,
    ) -> Result<String, Error> {
        Ok(format!(
            "vapid t={},k={}",
            self.encoded_json_web_token(audience, expires_at, subject)?,
            self.public_key_for_push_header()
        ))
    }

    pub fn crypto_key_header(&self) -> String {
        format!("p256ecdsa={}", self.public_key_for_push_header())
    }
}

pub fn encrypt(message: &[u8], p256dh: &str, auth: &str) -> Result<Vec<u8>, Error> {
    validate(message, p256dh, auth)?;
    if message.len() > MAX_MESSAGE_BYTES {
        return Err(Error::MessageTooBig);
    }
    let mut salt = [0_u8; 16];
    openssl::rand::rand_bytes(&mut salt).map_err(|_| Error::Encryption)?;
    let server = generate_server_key()?;
    encrypt_standard_with(message, p256dh, auth, salt, &server)
}

pub fn legacy_encrypt(message: &[u8], p256dh: &str, auth: &str) -> Result<LegacyPayload, Error> {
    validate(message, p256dh, auth)?;
    let mut salt = [0_u8; 16];
    openssl::rand::rand_bytes(&mut salt).map_err(|_| Error::Encryption)?;
    let server = generate_server_key()?;
    encrypt_legacy_with(message, p256dh, auth, salt, &server)
}

fn generate_server_key() -> Result<EcKey<openssl::pkey::Private>, Error> {
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).map_err(|_| Error::Encryption)?;
    EcKey::generate(&group).map_err(|_| Error::Encryption)
}

pub fn generate_vapid_key_pair() -> Result<(String, String), Error> {
    let key = generate_server_key()?;
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).map_err(|_| Error::Encryption)?;
    let mut context = BigNumContext::new().map_err(|_| Error::Encryption)?;
    let public = key
        .public_key()
        .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut context)
        .map_err(|_| Error::Encryption)?;
    let raw_private = key.private_key().to_vec();
    if raw_private.len() > 32 {
        return Err(Error::Encryption);
    }
    let mut private = vec![0_u8; 32 - raw_private.len()];
    private.extend_from_slice(&raw_private);
    Ok((
        urlsafe_encode64(&private, false),
        urlsafe_encode64(&public, false),
    ))
}

fn validate(message: &[u8], p256dh: &str, auth: &str) -> Result<(), Error> {
    if message.is_empty() {
        return Err(Error::BlankMessage);
    }
    if p256dh.is_empty() {
        return Err(Error::BlankPublicKey);
    }
    if auth.is_empty() {
        return Err(Error::BlankAuth);
    }
    Ok(())
}

fn encrypt_standard_with(
    message: &[u8],
    p256dh: &str,
    auth: &str,
    salt: [u8; 16],
    server: &EcKey<openssl::pkey::Private>,
) -> Result<Vec<u8>, Error> {
    let material = key_material(p256dh, auth, server)?;
    let mut info = b"WebPush: info\0".to_vec();
    info.extend_from_slice(&material.client_public);
    info.extend_from_slice(&material.server_public);

    let prk = hkdf(&material.shared_secret, &material.auth, &info, 32)?;
    let cek = hkdf(&prk, &salt, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce = hkdf(&prk, &salt, b"Content-Encoding: nonce\0", 12)?;

    let mut plaintext = message.to_vec();
    plaintext.push(2);
    let ciphertext = aes_128_gcm(&plaintext, &cek, &nonce)?;
    if ciphertext.len() > RECORD_SIZE as usize {
        return Err(Error::MessageTooBig);
    }

    let mut payload = Vec::with_capacity(21 + material.server_public.len() + ciphertext.len());
    payload.extend_from_slice(&salt);
    payload.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    payload.push(material.server_public.len() as u8);
    payload.extend_from_slice(&material.server_public);
    payload.extend_from_slice(&ciphertext);
    Ok(payload)
}

fn encrypt_legacy_with(
    message: &[u8],
    p256dh: &str,
    auth: &str,
    salt: [u8; 16],
    server: &EcKey<openssl::pkey::Private>,
) -> Result<LegacyPayload, Error> {
    let material = key_material(p256dh, auth, server)?;
    let prk = hkdf(
        &material.shared_secret,
        &material.auth,
        b"Content-Encoding: auth\0",
        32,
    )?;

    let mut context = vec![0];
    context.extend_from_slice(&(material.client_public.len() as u16).to_be_bytes());
    context.extend_from_slice(&material.client_public);
    context.extend_from_slice(&(material.server_public.len() as u16).to_be_bytes());
    context.extend_from_slice(&material.server_public);

    let mut cek_info = b"Content-Encoding: aesgcm\0P-256".to_vec();
    cek_info.extend_from_slice(&context);
    let mut nonce_info = b"Content-Encoding: nonce\0P-256".to_vec();
    nonce_info.extend_from_slice(&context);
    let cek = hkdf(&prk, &salt, &cek_info, 16)?;
    let nonce = hkdf(&prk, &salt, &nonce_info, 12)?;

    let mut plaintext = vec![0, 0];
    plaintext.extend_from_slice(message);
    Ok(LegacyPayload {
        ciphertext: aes_128_gcm(&plaintext, &cek, &nonce)?,
        salt,
        server_public_key: material.server_public,
    })
}

struct KeyMaterial {
    shared_secret: Vec<u8>,
    auth: Vec<u8>,
    client_public: Vec<u8>,
    server_public: Vec<u8>,
}

fn key_material(
    p256dh: &str,
    auth: &str,
    server: &EcKey<openssl::pkey::Private>,
) -> Result<KeyMaterial, Error> {
    let client_public = decode_webpush64(p256dh)?;
    let auth = decode_webpush64(auth)?;
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).map_err(|_| Error::Encryption)?;
    let mut context = BigNumContext::new().map_err(|_| Error::Encryption)?;
    let point =
        EcPoint::from_bytes(&group, &client_public, &mut context).map_err(|_| Error::InvalidKey)?;
    if point.is_infinity(&group)
        || !point
            .is_on_curve(&group, &mut context)
            .map_err(|_| Error::InvalidKey)?
    {
        return Err(Error::InvalidKey);
    }
    let client = EcKey::from_public_key(&group, &point).map_err(|_| Error::InvalidKey)?;
    let server_pkey = PKey::from_ec_key(server.clone()).map_err(|_| Error::Encryption)?;
    let client_pkey = PKey::from_ec_key(client).map_err(|_| Error::InvalidKey)?;
    let mut deriver = Deriver::new(&server_pkey).map_err(|_| Error::Encryption)?;
    deriver
        .set_peer(&client_pkey)
        .map_err(|_| Error::InvalidKey)?;
    let shared_secret = deriver.derive_to_vec().map_err(|_| Error::Encryption)?;
    let server_public = server
        .public_key()
        .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut context)
        .map_err(|_| Error::Encryption)?;
    Ok(KeyMaterial {
        shared_secret,
        auth,
        client_public,
        server_public,
    })
}

fn hkdf(ikm: &[u8], salt: &[u8], info: &[u8], length: usize) -> Result<Vec<u8>, Error> {
    let prk = hmac_sha256(salt, ikm)?;
    let mut output = Vec::with_capacity(length);
    let mut previous = Vec::new();
    for counter in 1_u8..=255 {
        let mut input = previous;
        input.extend_from_slice(info);
        input.push(counter);
        previous = hmac_sha256(&prk, &input)?;
        output.extend_from_slice(&previous);
        if output.len() >= length {
            output.truncate(length);
            return Ok(output);
        }
    }
    Err(Error::Encryption)
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> Result<Vec<u8>, Error> {
    let key = PKey::hmac(key).map_err(|_| Error::Encryption)?;
    let mut signer = Signer::new(MessageDigest::sha256(), &key).map_err(|_| Error::Encryption)?;
    signer.update(message).map_err(|_| Error::Encryption)?;
    signer.sign_to_vec().map_err(|_| Error::Encryption)
}

fn aes_128_gcm(plaintext: &[u8], key: &[u8], nonce: &[u8]) -> Result<Vec<u8>, Error> {
    let cipher = Cipher::aes_128_gcm();
    let mut crypter =
        Crypter::new(cipher, Mode::Encrypt, key, Some(nonce)).map_err(|_| Error::Encryption)?;
    let mut ciphertext = vec![0_u8; plaintext.len() + cipher.block_size()];
    let mut count = crypter
        .update(plaintext, &mut ciphertext)
        .map_err(|_| Error::Encryption)?;
    count += crypter
        .finalize(&mut ciphertext[count..])
        .map_err(|_| Error::Encryption)?;
    ciphertext.truncate(count);
    let mut tag = [0_u8; 16];
    crypter.get_tag(&mut tag).map_err(|_| Error::Encryption)?;
    ciphertext.extend_from_slice(&tag);
    Ok(ciphertext)
}

fn decode_webpush64(input: &str) -> Result<Vec<u8>, Error> {
    let mut normalized = input.replace('-', "+").replace('_', "/");
    if !normalized.ends_with('=') && !normalized.len().is_multiple_of(4) {
        normalized.extend(std::iter::repeat_n('=', (4 - normalized.len() % 4) % 4));
    }
    crate::vendor::base64::strict_decode64(&normalized).map_err(|_| Error::InvalidKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::pkey::Private;
    use serde_json::Value;

    fn subscription() -> (EcKey<openssl::pkey::Private>, String, String) {
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
        let key = EcKey::generate(&group).unwrap();
        let mut context = BigNumContext::new().unwrap();
        let public = key
            .public_key()
            .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut context)
            .unwrap();
        let p256dh = urlsafe_encode64(&public, true);
        let auth = urlsafe_encode64(b"0123456789abcdef", true);
        (key, p256dh, auth)
    }

    fn decrypt(
        client: &EcKey<Private>,
        server_public: &[u8],
        auth: &[u8],
        salt: &[u8],
        ciphertext: &[u8],
        legacy: bool,
    ) -> Vec<u8> {
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
        let mut context = BigNumContext::new().unwrap();
        let point = EcPoint::from_bytes(&group, server_public, &mut context).unwrap();
        let server = EcKey::from_public_key(&group, &point).unwrap();
        let client_pkey = PKey::from_ec_key(client.clone()).unwrap();
        let server_pkey = PKey::from_ec_key(server).unwrap();
        let mut deriver = Deriver::new(&client_pkey).unwrap();
        deriver.set_peer(&server_pkey).unwrap();
        let shared = deriver.derive_to_vec().unwrap();
        let client_public = client
            .public_key()
            .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut context)
            .unwrap();

        let (cek_info, nonce_info, prk) = if legacy {
            let mut context_bytes = vec![0];
            context_bytes.extend_from_slice(&(client_public.len() as u16).to_be_bytes());
            context_bytes.extend_from_slice(&client_public);
            context_bytes.extend_from_slice(&(server_public.len() as u16).to_be_bytes());
            context_bytes.extend_from_slice(server_public);
            let mut cek = b"Content-Encoding: aesgcm\0P-256".to_vec();
            cek.extend_from_slice(&context_bytes);
            let mut nonce = b"Content-Encoding: nonce\0P-256".to_vec();
            nonce.extend_from_slice(&context_bytes);
            (
                cek,
                nonce,
                hkdf(&shared, auth, b"Content-Encoding: auth\0", 32).unwrap(),
            )
        } else {
            let mut info = b"WebPush: info\0".to_vec();
            info.extend_from_slice(&client_public);
            info.extend_from_slice(server_public);
            (
                b"Content-Encoding: aes128gcm\0".to_vec(),
                b"Content-Encoding: nonce\0".to_vec(),
                hkdf(&shared, auth, &info, 32).unwrap(),
            )
        };
        let cek = hkdf(&prk, salt, &cek_info, 16).unwrap();
        let nonce = hkdf(&prk, salt, &nonce_info, 12).unwrap();
        let split = ciphertext.len() - 16;
        let cipher = Cipher::aes_128_gcm();
        let mut crypter = Crypter::new(cipher, Mode::Decrypt, &cek, Some(&nonce)).unwrap();
        crypter.set_tag(&ciphertext[split..]).unwrap();
        let mut out = vec![0; split + cipher.block_size()];
        let mut count = crypter.update(&ciphertext[..split], &mut out).unwrap();
        count += crypter.finalize(&mut out[count..]).unwrap();
        out.truncate(count);
        out
    }

    fn b64(value: &str) -> Vec<u8> {
        crate::vendor::base64::strict_decode64(value).unwrap()
    }

    #[test]
    fn validates_the_gem_boundaries() {
        let (_, public, auth) = subscription();
        assert!(matches!(
            encrypt(b"", &public, &auth),
            Err(Error::BlankMessage)
        ));
        assert!(matches!(
            encrypt(b"x", "", &auth),
            Err(Error::BlankPublicKey)
        ));
        assert!(matches!(encrypt(b"x", &public, ""), Err(Error::BlankAuth)));
        assert!(matches!(
            encrypt(&vec![b'x'; MAX_MESSAGE_BYTES + 1], &public, &auth),
            Err(Error::MessageTooBig)
        ));
        assert!(encrypt(
            b"x",
            public.trim_end_matches('='),
            auth.trim_end_matches('=')
        )
        .is_ok());
    }

    #[test]
    fn standard_record_has_the_rfc8291_wire_shape() {
        let (_, public, auth) = subscription();
        let payload = encrypt(b"Hello World", &public, &auth).unwrap();
        assert_eq!(&payload[16..20], &RECORD_SIZE.to_be_bytes());
        assert_eq!(payload[20], 65);
        assert_eq!(payload.len(), 21 + 65 + 11 + 1 + 16);
        assert_eq!(payload[21], 4, "uncompressed P-256 point");
    }

    #[test]
    fn legacy_returns_the_three_header_parts() {
        let (_, public, auth) = subscription();
        let payload = legacy_encrypt(b"Hello World", &public, &auth).unwrap();
        assert_eq!(payload.salt.len(), 16);
        assert_eq!(payload.server_public_key.len(), 65);
        assert_eq!(payload.ciphertext.len(), 2 + 11 + 16);
    }

    #[test]
    fn decrypts_documents_written_by_the_ruby_gem() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/webpush_encryption.json"))
                .unwrap();
        let client =
            EcKey::private_key_from_der(&b64(fixture["private_key"].as_str().unwrap())).unwrap();
        let auth = decode_webpush64(fixture["auth"].as_str().unwrap()).unwrap();

        let standard = b64(fixture["standard"].as_str().unwrap());
        let id_len = standard[20] as usize;
        let server = &standard[21..21 + id_len];
        let plaintext = decrypt(
            &client,
            server,
            &auth,
            &standard[..16],
            &standard[21 + id_len..],
            false,
        );
        assert_eq!(plaintext, b"Hello World\x02");

        let legacy = &fixture["legacy"];
        let plaintext = decrypt(
            &client,
            &b64(legacy["server_public_key"].as_str().unwrap()),
            &auth,
            &b64(legacy["salt"].as_str().unwrap()),
            &b64(legacy["ciphertext"].as_str().unwrap()),
            true,
        );
        assert_eq!(plaintext, b"\0\0Hello World");
    }

    #[test]
    fn vapid_jwt_has_the_jwt_gems_bytes_and_a_valid_raw_es256_signature() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/webpush_encryption.json"))
                .unwrap();
        let client =
            EcKey::private_key_from_der(&b64(fixture["private_key"].as_str().unwrap())).unwrap();
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
        let mut context = BigNumContext::new().unwrap();
        let public_bytes = client
            .public_key()
            .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut context)
            .unwrap();
        let private_bytes = client.private_key().to_vec();
        let vapid = VapidKey::from_keys(
            &urlsafe_encode64(&public_bytes, true),
            &urlsafe_encode64(&private_bytes, true),
        )
        .unwrap();
        let jwt = vapid
            .encoded_json_web_token(
                "https://push.example",
                1_234_567_890,
                "mailto:admin@example.com",
            )
            .unwrap();
        let segments: Vec<&str> = jwt.split('.').collect();
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0], "eyJ0eXAiOiJKV1QiLCJhbGciOiJFUzI1NiJ9");
        assert_eq!(
            segments[1],
            "eyJhdWQiOiJodHRwczovL3B1c2guZXhhbXBsZSIsImV4cCI6MTIzNDU2Nzg5MCwic3ViIjoibWFpbHRvOmFkbWluQGV4YW1wbGUuY29tIn0"
        );

        let signature = decode_webpush64(segments[2]).unwrap();
        assert_eq!(signature.len(), 64, "JWT ES256 is raw r||s, not DER");
        let r = openssl::bn::BigNum::from_slice(&signature[..32]).unwrap();
        let s = openssl::bn::BigNum::from_slice(&signature[32..]).unwrap();
        let signature = EcdsaSig::from_private_components(r, s).unwrap();
        use sha2::Digest;
        let digest = sha2::Sha256::digest(format!("{}.{}", segments[0], segments[1]));
        assert!(signature.verify(&digest, &client).unwrap());

        assert!(vapid
            .standard_authorization_header(
                "https://push.example",
                1_234_567_890,
                "mailto:admin@example.com"
            )
            .unwrap()
            .starts_with("vapid t="));
        assert!(vapid
            .legacy_authorization_header(
                "https://push.example",
                1_234_567_890,
                "mailto:admin@example.com"
            )
            .unwrap()
            .starts_with("WebPush "));
        assert!(vapid.crypto_key_header().starts_with("p256ecdsa="));
    }
}
