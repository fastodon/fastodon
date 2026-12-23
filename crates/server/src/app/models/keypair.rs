use std::sync::OnceLock;

use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use regex::Regex;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::vendor::active_record_encryption;

pub const TYPE_RSA: i32 = 0;
pub const TYPE_ED25519: i32 = 1;
pub const TYPE_ML_DSA_44: i32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Keypair {
    pub id: i64,
    pub account_id: i64,
    pub uri: String,
    pub local_fragment: Option<String>,
    pub public_key: String,
    #[sqlx(rename = "private_key")]
    pub encrypted_private_key: Option<String>,
    pub revoked: bool,
    #[sqlx(rename = "type")]
    pub key_type: i32,
    pub expires_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const COLUMNS: &str = "id, account_id, COALESCE(uri, '') AS uri, local_fragment, public_key, private_key, revoked, type, \
     expires_at, created_at, updated_at";

/// A failed validation. The two uniqueness validations (`uri`, and `local_fragment` per account)
/// are left to the unique indexes they mirror.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    UriBlank,
    UriPresent,
    UriCrossOrigin,
    LocalFragmentBlank,
    LocalFragmentInvalid,
    LocalFragmentPresent,
    PublicKeyBlank,
    PrivateKeyBlank,
    PrivateKeyPresent,
}

impl Error {
    /// The attribute and the error, as `errors.details` names them.
    pub fn detail(self) -> (&'static str, &'static str) {
        match self {
            Error::UriBlank => ("uri", "blank"),
            Error::UriPresent => ("uri", "present"),
            Error::UriCrossOrigin => ("uri", "cross_origin"),
            Error::LocalFragmentBlank => ("local_fragment", "blank"),
            Error::LocalFragmentInvalid => ("local_fragment", "invalid"),
            Error::LocalFragmentPresent => ("local_fragment", "present"),
            Error::PublicKeyBlank => ("public_key", "blank"),
            Error::PrivateKeyBlank => ("private_key", "blank"),
            Error::PrivateKeyPresent => ("private_key", "present"),
        }
    }
}

/// `valid?` raised: `validate_uri_origin` could not read a host from the key's URI or the
/// actor's (`non_matching_uri_hosts?` calls `casecmp` on a nil host, or the parse fails).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UriOriginUnreadable;

/// The attributes the validations read.
#[derive(Debug, Clone, Copy, Default)]
pub struct Candidate<'a> {
    pub uri: Option<&'a str>,
    pub local_fragment: Option<&'a str>,
    pub public_key: Option<&'a str>,
    pub private_key: Option<&'a str>,
}

#[derive(Debug)]
pub enum KeyError {
    Encryption(active_record_encryption::Error),
    Openssl(openssl::error::ErrorStack),
}

impl From<active_record_encryption::Error> for KeyError {
    fn from(error: active_record_encryption::Error) -> Self {
        KeyError::Encryption(error)
    }
}

impl From<openssl::error::ErrorStack> for KeyError {
    fn from(error: openssl::error::ErrorStack) -> Self {
        KeyError::Openssl(error)
    }
}

impl Keypair {
    pub fn full_uri(&self, account_uri: &str) -> String {
        self.local_fragment
            .as_deref()
            .map(|fragment| format!("{account_uri}{fragment}"))
            .unwrap_or_else(|| self.uri.clone())
    }

    pub fn expires(&self) -> bool {
        self.expires_at.is_some()
    }

    pub fn expired(&self, now: NaiveDateTime) -> bool {
        matches!(self.expires_at, Some(at) if at < now)
    }

    pub fn usable(&self, now: NaiveDateTime) -> bool {
        !self.revoked && !self.expired(now)
    }

    pub fn private_key(
        &self,
        encryption: &active_record_encryption::Config,
    ) -> Result<Option<String>, active_record_encryption::Error> {
        self.encrypted_private_key
            .as_deref()
            .map(|value| {
                active_record_encryption::decrypt_or_plaintext(value, &encryption.encryption_key())
            })
            .transpose()
    }

    pub fn keypair(
        &self,
        encryption: &active_record_encryption::Config,
    ) -> Result<openssl::rsa::Rsa<openssl::pkey::Private>, KeyError> {
        let private_key = self.private_key(encryption)?;
        let pem = private_key.as_deref().unwrap_or(&self.public_key);
        Ok(openssl::rsa::Rsa::private_key_from_pem(pem.as_bytes())?)
    }

    pub fn public_key(
        &self,
        encryption: &active_record_encryption::Config,
    ) -> Result<openssl::pkey::PKey<openssl::pkey::Public>, KeyError> {
        let private_key = self.private_key(encryption)?;
        let pem = private_key.as_deref().unwrap_or(&self.public_key);
        let rsa = openssl::rsa::Rsa::public_key_from_pem(pem.as_bytes()).or_else(|_| {
            openssl::rsa::Rsa::private_key_from_pem(pem.as_bytes()).and_then(|key| {
                openssl::rsa::Rsa::from_public_components(key.n().to_owned()?, key.e().to_owned()?)
            })
        })?;
        Ok(openssl::pkey::PKey::from_rsa(rsa)?)
    }
}

pub async fn insert_local(
    connection: &mut sqlx::PgConnection,
    account_id: i64,
    local_fragment: &str,
    public_key: &str,
    private_key: &str,
) -> AppResult<()> {
    let environment = crate::config::env::process();
    let stored_private_key = match active_record_encryption::Config::from_env(environment) {
        Some(encryption) => {
            active_record_encryption::encrypt(private_key, &encryption.encryption_key())
                .map_err(|error| crate::error::AppError::Internal(error.to_string()))?
        }
        None => private_key.to_owned(),
    };
    sqlx::query(
        "INSERT INTO keypairs \
         (account_id, uri, local_fragment, public_key, private_key, revoked, type, created_at, updated_at) \
         VALUES ($1, NULL, $2, $3, $4, FALSE, $5, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(account_id)
    .bind(local_fragment)
    .bind(public_key)
    .bind(stored_private_key)
    .bind(TYPE_RSA)
    .execute(connection)
    .await?;
    Ok(())
}

pub fn generated_local_fragment() -> String {
    format!("#rsa-{}", crate::vendor::secure_random::hex(8))
}

pub async fn local_signing_key(
    pool: &PgPool,
    account_id: i64,
    now: NaiveDateTime,
) -> AppResult<Option<Keypair>> {
    Ok(sqlx::query_as::<_, Keypair>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM keypairs WHERE account_id = $1 AND type = $2 \
         AND revoked = FALSE AND (expires_at IS NULL OR expires_at > $3) ORDER BY id LIMIT 1"
    )))
    .bind(account_id)
    .bind(TYPE_RSA)
    .bind(now)
    .fetch_optional(pool)
    .await?)
}

/// A local account's signing material, as Mastodon 5 keeps it: the first usable RSA keypair's
/// decrypted private key, its key id (`full_uri`) and public key. `None` when the account has no
/// usable local keypair (the `accounts.private_key` column it once fell back on is gone).
pub struct LocalSigningKey {
    pub private_key: String,
    pub key_id: String,
    pub public_key: String,
}

pub async fn local_signing_material(
    pool: &PgPool,
    account_id: i64,
    account_uri: &str,
    now: NaiveDateTime,
) -> AppResult<Option<LocalSigningKey>> {
    let Some(keypair) = local_signing_key(pool, account_id, now).await? else {
        return Ok(None);
    };
    let environment = crate::config::env::process();
    let encryption = crate::vendor::active_record_encryption::Config::from_env(environment);
    let private_key = match encryption.as_ref() {
        Some(encryption) => keypair
            .private_key(encryption)
            .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?,
        None => keypair.encrypted_private_key.clone(),
    };
    Ok(private_key
        .filter(|key| !crate::vendor::ruby_string::is_blank(key))
        .map(|private_key| LocalSigningKey {
            private_key,
            key_id: keypair.full_uri(account_uri),
            public_key: keypair.public_key.clone(),
        }))
}

/// `format: { with: /\A#[A-Z0-9-]+\Z/i }`; `\Z` also matches before a final newline.
fn local_fragment_format() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\A#[A-Z0-9-]+\n?\z").expect("the format is valid"))
}

fn present(value: Option<&str>) -> bool {
    value.is_some_and(|value| !is_blank(value))
}

/// The model's validations, in declaration order, for a keypair of the account whose locality
/// and `uri` are given.
pub fn validate(
    candidate: &Candidate<'_>,
    account_is_local: bool,
    account_uri: Option<&str>,
) -> Result<Vec<Error>, UriOriginUnreadable> {
    let mut errors = Vec::new();

    if account_is_local {
        if present(candidate.uri) {
            errors.push(Error::UriPresent);
        }
    } else {
        if !present(candidate.uri) {
            errors.push(Error::UriBlank);
        }
        let non_matching = crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
            candidate.uri.unwrap_or_default(),
            account_uri,
        )
        .ok_or(UriOriginUnreadable)?;
        if non_matching {
            errors.push(Error::UriCrossOrigin);
        }
    }

    if account_is_local {
        if !present(candidate.local_fragment) {
            errors.push(Error::LocalFragmentBlank);
        }
        if !local_fragment_format().is_match(candidate.local_fragment.unwrap_or_default()) {
            errors.push(Error::LocalFragmentInvalid);
        }
    } else if present(candidate.local_fragment) {
        errors.push(Error::LocalFragmentPresent);
    }

    if !present(candidate.public_key) {
        errors.push(Error::PublicKeyBlank);
    }

    match (account_is_local, present(candidate.private_key)) {
        (true, false) => errors.push(Error::PrivateKeyBlank),
        (false, true) => errors.push(Error::PrivateKeyPresent),
        _ => {}
    }

    Ok(errors)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKeyRecord {
    pub uri: String,
    pub public_key: String,
    pub key_type: i32,
    pub expires_at: Option<NaiveDateTime>,
    pub revoked: bool,
}

pub fn decode_multikey(value: &str) -> Option<(i32, String)> {
    let (_, decoded) = multibase::decode(value).ok()?;
    let (codec, offset) = decode_varint(&decoded)?;
    let key = decoded.get(offset..)?;
    match codec {
        0x1205 => {
            let rsa = openssl::rsa::Rsa::public_key_from_der(key)
                .or_else(|_| openssl::rsa::Rsa::public_key_from_der_pkcs1(key))
                .ok()?;
            let pem = String::from_utf8(rsa.public_key_to_pem().ok()?).ok()?;
            Some((TYPE_RSA, pem))
        }
        0xED if key.len() == 32 => Some((
            TYPE_ED25519,
            pem_with_header(
                &[
                    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
                ],
                key,
            ),
        )),
        0x1210 if key.len() == 1312 => Some((
            TYPE_ML_DSA_44,
            pem_with_header(
                &[
                    0x30, 0x82, 0x05, 0x32, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65,
                    0x03, 0x04, 0x03, 0x11, 0x03, 0x82, 0x05, 0x21, 0x00,
                ],
                key,
            ),
        )),
        _ => None,
    }
}

fn decode_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0_u64;
    for (index, byte) in bytes.iter().copied().take(10).enumerate() {
        value |= u64::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            return Some((value, index + 1));
        }
    }
    None
}

fn pem_with_header(header: &[u8], key: &[u8]) -> String {
    let mut der = Vec::with_capacity(header.len() + key.len());
    der.extend_from_slice(header);
    der.extend_from_slice(key);
    let encoded = crate::vendor::base64::strict_encode64(&der);
    let mut pem = String::with_capacity(encoded.len() + encoded.len() / 64 + 56);
    pem.push_str("-----BEGIN PUBLIC KEY-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        pem.push('\n');
    }
    pem.push_str("-----END PUBLIC KEY-----\n");
    pem
}

pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Keypair>> {
    Ok(sqlx::query_as::<_, Keypair>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM keypairs WHERE account_id = $1 ORDER BY id"
    )))
    .bind(account_id)
    .fetch_all(pool)
    .await?)
}

pub async fn replace_for_account(
    pool: &PgPool,
    account_id: i64,
    records: &[PublicKeyRecord],
) -> AppResult<()> {
    let uris: Vec<String> = records.iter().map(|record| record.uri.clone()).collect();
    let public_keys: Vec<String> = records
        .iter()
        .map(|record| record.public_key.clone())
        .collect();
    let key_types: Vec<i32> = records.iter().map(|record| record.key_type).collect();
    let expires_at: Vec<Option<NaiveDateTime>> =
        records.iter().map(|record| record.expires_at).collect();
    let revoked: Vec<bool> = records.iter().map(|record| record.revoked).collect();

    let mut transaction = pool.begin().await?;

    if !records.is_empty() {
        sqlx::query(
            "INSERT INTO keypairs \
             (account_id, uri, public_key, type, expires_at, revoked, created_at, updated_at) \
             SELECT $1, uri, public_key, key_type, expires_at, revoked, \
                    (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC') \
             FROM UNNEST($2::text[], $3::text[], $4::integer[], $5::timestamp[], $6::boolean[]) \
                  AS input(uri, public_key, key_type, expires_at, revoked) \
             ON CONFLICT (uri) DO UPDATE SET account_id = EXCLUDED.account_id, \
                 public_key = EXCLUDED.public_key, type = EXCLUDED.type, \
                 expires_at = EXCLUDED.expires_at, revoked = EXCLUDED.revoked, \
                 updated_at = EXCLUDED.updated_at",
        )
        .bind(account_id)
        .bind(&uris)
        .bind(&public_keys)
        .bind(&key_types)
        .bind(&expires_at)
        .bind(&revoked)
        .execute(&mut *transaction)
        .await?;
    }

    sqlx::query("DELETE FROM keypairs WHERE account_id = $1 AND NOT (uri = ANY($2))")
        .bind(account_id)
        .bind(&uris)
        .execute(&mut *transaction)
        .await?;

    transaction.commit().await?;
    Ok(())
}

pub async fn find_by_uri(pool: &PgPool, uri: &str) -> AppResult<Option<Keypair>> {
    Ok(sqlx::query_as::<_, Keypair>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM keypairs WHERE uri = $1"
    )))
    .bind(uri)
    .fetch_optional(pool)
    .await?)
}

pub async fn upsert_remote(
    pool: &PgPool,
    account_id: i64,
    uri: &str,
    public_key: &str,
    key_type: i32,
) -> AppResult<Keypair> {
    Ok(sqlx::query_as::<_, Keypair>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO keypairs \
         (account_id, uri, public_key, type, revoked, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, FALSE, (now() AT TIME ZONE 'UTC'), \
                 (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (uri) DO UPDATE SET account_id = EXCLUDED.account_id, \
             public_key = EXCLUDED.public_key, type = EXCLUDED.type, revoked = FALSE, \
             updated_at = EXCLUDED.updated_at RETURNING {COLUMNS}"
    )))
    .bind(account_id)
    .bind(uri)
    .bind(public_key)
    .bind(key_type)
    .fetch_one(pool)
    .await?)
}

pub async fn unexpired(pool: &PgPool, now: NaiveDateTime) -> AppResult<Vec<Keypair>> {
    Ok(sqlx::query_as::<_, Keypair>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM keypairs \
         WHERE expires_at IS NULL OR NOT (expires_at <= $1) ORDER BY id"
    )))
    .bind(now)
    .fetch_all(pool)
    .await?)
}

pub async fn usable(pool: &PgPool, now: NaiveDateTime) -> AppResult<Vec<Keypair>> {
    Ok(sqlx::query_as::<_, Keypair>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM keypairs \
         WHERE (expires_at IS NULL OR NOT (expires_at <= $1)) AND revoked = FALSE ORDER BY id"
    )))
    .bind(now)
    .fetch_all(pool)
    .await?)
}

/// `Keypair.from_legacy_account`: an unsaved RSA keypair over `accounts.public_key`, without a
/// private key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyKeypair {
    pub account_id: i64,
    pub uri: String,
    pub public_key: String,
    pub key_type: i32,
}

pub fn from_legacy_account(
    account: &AccountRow,
    uri: Option<&str>,
    key_uri_for_account: &str,
) -> LegacyKeypair {
    LegacyKeypair {
        account_id: account.id,
        uri: match uri {
            Some(uri) if !is_blank(uri) => uri.to_owned(),
            _ => key_uri_for_account.to_owned(),
        },
        public_key: account.public_key.clone(),
        key_type: TYPE_RSA,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromKeyid {
    Stored(Box<Keypair>),
    Legacy(LegacyKeypair),
    None,
}

fn account_target(account: &AccountRow) -> crate::app::lib::activitypub_tag_manager::Target {
    crate::app::lib::activitypub_tag_manager::Target::Account(
        crate::app::lib::activitypub_tag_manager::AccountRef {
            id: account.id,
            username: account.username.clone(),
            local: account.is_local(),
            instance_actor: account.is_instance_actor(),
            numeric_ap_id: account.is_numeric_ap_id(),
            uri: Some(account.uri.clone()).filter(|uri| !uri.is_empty()),
            url: account.url.clone(),
            followers_url: Some(account.followers_url.clone()).filter(|url| !url.is_empty()),
        },
    )
}

/// `ActivityPub::TagManager.instance.key_uri_for(account)`
pub fn account_key_uri(
    uris: &crate::app::lib::activitypub_tag_manager::Uris,
    account: &AccountRow,
) -> String {
    uris.key_uri_for(&account_target(account))
}

/// `ActivityPub::TagManager.instance.uri_for(account)`, which `full_uri` prefixes a local
/// fragment with.
pub fn account_uri(
    uris: &crate::app::lib::activitypub_tag_manager::Uris,
    account: &AccountRow,
) -> Option<String> {
    uris.uri_for(&account_target(account))
}

pub async fn from_keyid(
    pool: &PgPool,
    uri: &str,
    uris: &crate::app::lib::activitypub_tag_manager::Uris,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
    ostatus: &crate::app::lib::ostatus::tag_manager::OStatusTagManager,
) -> AppResult<FromKeyid> {
    if let Some(keypair) = find_by_uri(pool, uri).await? {
        return Ok(FromKeyid::Stored(Box::new(keypair)));
    }

    let resolved = crate::app::lib::activitypub_tag_manager::uri_to_actor(
        pool,
        Some(uri),
        tag_manager,
        ostatus,
    )
    .await?;
    let Some(resolved) = resolved else {
        return Ok(FromKeyid::None);
    };
    let Some(account) = crate::models::account::find_by_id(pool, resolved.id).await? else {
        return Ok(FromKeyid::None);
    };
    if is_blank(&account.public_key) {
        return Ok(FromKeyid::None);
    }
    let key_uri = account_key_uri(uris, &account);
    Ok(FromKeyid::Legacy(from_legacy_account(
        &account,
        Some(uri),
        &key_uri,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> NaiveDateTime {
        chrono::DateTime::from_timestamp(seconds, 0)
            .unwrap()
            .naive_utc()
    }

    fn row(revoked: bool, expires_at: Option<i64>) -> Keypair {
        Keypair {
            id: 1,
            account_id: 2,
            uri: "https://example.com/users/alice#main-key".to_owned(),
            local_fragment: None,
            public_key: String::new(),
            encrypted_private_key: None,
            revoked,
            key_type: TYPE_RSA,
            expires_at: expires_at.map(at),
            created_at: at(0),
            updated_at: at(0),
        }
    }

    #[test]
    fn usable_is_neither_revoked_nor_expired() {
        assert!(row(false, None).usable(at(100)));
        assert!(!row(true, None).usable(at(100)));
        assert!(!row(false, Some(99)).usable(at(100)));
        assert!(row(false, Some(100)).usable(at(100)));
        assert!(row(false, Some(101)).usable(at(100)));
    }

    #[test]
    fn expires_tracks_the_column_and_not_the_clock() {
        assert!(!row(false, None).expires());
        assert!(row(false, Some(0)).expires());
    }

    #[test]
    fn validation_follows_the_account_locality() {
        let local = Candidate {
            local_fragment: Some("#main-key"),
            public_key: Some("pub"),
            private_key: Some("priv"),
            ..Candidate::default()
        };
        assert_eq!(validate(&local, true, None), Ok(vec![]));
        assert_eq!(
            validate(
                &Candidate {
                    uri: Some("https://example.com/k"),
                    local_fragment: None,
                    private_key: None,
                    ..local
                },
                true,
                None
            ),
            Ok(vec![
                Error::UriPresent,
                Error::LocalFragmentBlank,
                Error::LocalFragmentInvalid,
                Error::PrivateKeyBlank,
            ])
        );
        assert_eq!(
            validate(
                &Candidate {
                    local_fragment: Some("#main-key\n"),
                    ..local
                },
                true,
                None
            ),
            Ok(vec![])
        );

        let remote = Candidate {
            uri: Some("https://example.com/users/a#main-key"),
            public_key: Some("pub"),
            ..Candidate::default()
        };
        let actor = Some("https://EXAMPLE.com/users/a");
        assert_eq!(validate(&remote, false, actor), Ok(vec![]));
        assert_eq!(
            validate(
                &Candidate {
                    uri: Some("https://other.example/k"),
                    local_fragment: Some("#k"),
                    private_key: Some("priv"),
                    ..remote
                },
                false,
                actor
            ),
            Ok(vec![
                Error::UriCrossOrigin,
                Error::LocalFragmentPresent,
                Error::PrivateKeyPresent,
            ])
        );
        assert_eq!(
            validate(
                &Candidate {
                    uri: None,
                    ..remote
                },
                false,
                actor
            ),
            Err(UriOriginUnreadable)
        );
    }
}
