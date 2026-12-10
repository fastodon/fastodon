use chrono::{DateTime, Duration, NaiveDateTime, SecondsFormat, Utc};
use openssl::bn::BigNumContext;
use openssl::ec::{EcGroup, EcPoint};
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::PKey;
use openssl::sign::Signer;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const UNSUBSCRIBE_TTL: Duration = Duration::hours(48);

const COLUMNS: &str =
    "id, data, endpoint, key_auth, key_p256dh, standard, created_at, updated_at, \
                       access_token_id, user_id";
const UNSUBSCRIBE_SALT: &[u8] = b"active_record/token_for";
const UNSUBSCRIBE_PURPOSE: &str = "Web::PushSubscription\nunsubscribe\n172800";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct WebPushSubscription {
    pub id: i64,
    pub data: Option<Json<Value>>,
    pub endpoint: String,
    pub key_auth: String,
    pub key_p256dh: String,
    pub standard: bool,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub access_token_id: i64,
    pub user_id: i64,
}

#[derive(Debug, Clone)]
pub struct NewWebPushSubscription {
    pub id: Option<i64>,
    pub data: Option<Value>,
    pub endpoint: Option<String>,
    pub key_auth: Option<String>,
    pub key_p256dh: Option<String>,
    pub standard: bool,
    pub access_token_id: Option<i64>,
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    EndpointBlank,
    EndpointInvalid,
    KeyP256dhBlank,
    KeyAuthBlank,
    InvalidKey,
}

pub const MODEL_NAME: &str = "web/push_subscription";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::EndpointBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "endpoint", "blank",
            ),
            Self::EndpointInvalid => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "endpoint", "invalid",
            ),
            Self::KeyP256dhBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "key_p256dh",
                "blank",
            ),
            Self::KeyAuthBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "key_auth", "blank",
            ),
            Self::InvalidKey => crate::app::lib::validation_error_formatter::Entry::base_message(
                MODEL_NAME,
                "crypto.errors.invalid_key",
            ),
        }
    }
}

fn json_truthy(value: Option<&Value>) -> bool {
    value.is_some_and(crate::vendor::active_model::truthy_json)
}

fn dig1<'a>(data: Option<&'a Value>, key: &str) -> Result<Option<&'a Value>, ()> {
    match data {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(map.get(key)),
        Some(_) => Err(()),
    }
}

#[derive(Clone, Copy)]
enum Policy {
    Allow,
    Deny,
    RecipientFollowsSender,
    SenderFollowsRecipient,
}

fn policy(data: Option<&Value>) -> Policy {
    let Ok(value) = dig1(data, "policy") else {
        return Policy::Deny;
    };

    match value {
        None | Some(Value::Null) => Policy::Allow,
        Some(Value::String(value)) => match value.as_str() {
            "all" => Policy::Allow,
            "followed" => Policy::RecipientFollowsSender,
            "follower" => Policy::SenderFollowsRecipient,
            _ => Policy::Deny,
        },
        Some(_) => Policy::Deny,
    }
}

pub fn policy_allows(
    data: Option<&Value>,
    account_follows_from: bool,
    from_follows_account: bool,
) -> bool {
    match policy(data) {
        Policy::Allow => true,
        Policy::Deny => false,
        Policy::RecipientFollowsSender => account_follows_from,
        Policy::SenderFollowsRecipient => from_follows_account,
    }
}

pub fn alert_enabled(data: Option<&Value>, notification_type: &str) -> bool {
    let Ok(alerts) = dig1(data, "alerts") else {
        return false;
    };

    let alert = match alerts {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => map.get(notification_type),
        Some(_) => return false,
    };

    json_truthy(alert)
}

pub fn pushable(
    data: Option<&Value>,
    notification_type: &str,
    account_follows_from: bool,
    from_follows_account: bool,
) -> bool {
    policy_allows(data, account_follows_from, from_follows_account)
        && alert_enabled(data, notification_type)
}

pub fn validation_errors(
    endpoint: Option<&str>,
    key_p256dh: Option<&str>,
    key_auth: Option<&str>,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    if crate::vendor::ruby_string::is_nil_or_blank(endpoint) {
        errors.push(ValidationError::EndpointBlank);
    }
    if !endpoint.is_some_and(crate::validators::url::is_compliant) {
        errors.push(ValidationError::EndpointInvalid);
    }
    if crate::vendor::ruby_string::is_nil_or_blank(key_p256dh) {
        errors.push(ValidationError::KeyP256dhBlank);
    }
    if crate::vendor::ruby_string::is_nil_or_blank(key_auth) {
        errors.push(ValidationError::KeyAuthBlank);
    }
    if !valid_web_push_keys(key_p256dh, key_auth) {
        errors.push(ValidationError::InvalidKey);
    }

    errors
}

fn valid_web_push_keys(key_p256dh: Option<&str>, key_auth: Option<&str>) -> bool {
    let (Some(key_p256dh), Some(key_auth)) = (key_p256dh, key_auth) else {
        return false;
    };
    if key_p256dh.is_empty() || key_auth.is_empty() {
        return false;
    }

    let Ok(point_bytes) = decode_webpush64(key_p256dh) else {
        return false;
    };
    if decode_webpush64(key_auth).is_err() {
        return false;
    }

    let point_bytes = point_bytes
        .iter()
        .skip_while(|byte| **byte == 0)
        .copied()
        .collect::<Vec<_>>();
    if point_bytes.is_empty() {
        return false;
    }

    let Ok(group) = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1) else {
        return false;
    };
    let Ok(mut context) = BigNumContext::new() else {
        return false;
    };
    let Ok(point) = EcPoint::from_bytes(&group, &point_bytes, &mut context) else {
        return false;
    };
    !point.is_infinity(&group) && point.is_on_curve(&group, &mut context).unwrap_or(false)
}

impl WebPushSubscription {
    pub fn data_value(&self) -> Option<&Value> {
        self.data.as_ref().map(|data| &data.0)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<WebPushSubscription> {
        sqlx::query_as::<_, WebPushSubscription>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM web_push_subscriptions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn valid_persisted(&self, pool: &PgPool) -> AppResult<bool> {
        if !validation_errors(
            Some(&self.endpoint),
            Some(&self.key_p256dh),
            Some(&self.key_auth),
        )
        .is_empty()
        {
            return Ok(false);
        }
        Ok(association_exists(pool, "users", Some(self.user_id)).await?
            && association_exists(pool, "oauth_access_tokens", Some(self.access_token_id)).await?)
    }

    pub async fn locale(&self, pool: &PgPool) -> AppResult<Option<String>> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT locale FROM users WHERE id = $1")
                .bind(self.user_id)
                .fetch_optional(pool)
                .await?;
        Ok(row.and_then(|(locale,)| locale))
    }

    pub async fn associated_access_token(&self, pool: &PgPool) -> AppResult<Option<String>> {
        sqlx::query_scalar("SELECT token FROM oauth_access_tokens WHERE id = $1")
            .bind(self.access_token_id)
            .fetch_optional(pool)
            .await
            .map_err(AppError::from)
    }

    pub async fn session_activation_id(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        sqlx::query_scalar("SELECT id FROM session_activations WHERE web_push_subscription_id = $1")
            .bind(self.id)
            .fetch_optional(pool)
            .await
            .map_err(AppError::from)
    }

    pub async fn create(
        pool: &PgPool,
        new_subscription: NewWebPushSubscription,
    ) -> AppResult<WebPushSubscription> {
        let mut errors = Vec::new();
        if !association_exists(pool, "users", new_subscription.user_id).await? {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "user", "required",
            ));
        }
        if !association_exists(
            pool,
            "oauth_access_tokens",
            new_subscription.access_token_id,
        )
        .await?
        {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "access_token",
                "required",
            ));
        }
        errors.extend(
            validation_errors(
                new_subscription.endpoint.as_deref(),
                new_subscription.key_p256dh.as_deref(),
                new_subscription.key_auth.as_deref(),
            )
            .into_iter()
            .map(ValidationError::entry),
        );
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let user_id = new_subscription.user_id.expect("validated user id");
        let access_token_id = new_subscription
            .access_token_id
            .expect("validated access token id");
        let endpoint = new_subscription.endpoint.expect("validated endpoint");
        let key_auth = new_subscription.key_auth.expect("validated key_auth");
        let key_p256dh = new_subscription.key_p256dh.expect("validated key_p256dh");
        let data = new_subscription.data.map(Json);

        let row = if let Some(id) = new_subscription.id {
            sqlx::query_as::<_, WebPushSubscription>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO web_push_subscriptions \
                    (id, data, endpoint, key_auth, key_p256dh, standard, access_token_id, user_id, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, now(), now()) \
                 RETURNING {COLUMNS}"
            )))
            .bind(id)
            .bind(data)
            .bind(endpoint)
            .bind(key_auth)
            .bind(key_p256dh)
            .bind(new_subscription.standard)
            .bind(access_token_id)
            .bind(user_id)
            .fetch_one(pool)
            .await?
        } else {
            sqlx::query_as::<_, WebPushSubscription>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO web_push_subscriptions \
                    (data, endpoint, key_auth, key_p256dh, standard, access_token_id, user_id, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, now(), now()) \
                 RETURNING {COLUMNS}"
            )))
            .bind(data)
            .bind(endpoint)
            .bind(key_auth)
            .bind(key_p256dh)
            .bind(new_subscription.standard)
            .bind(access_token_id)
            .bind(user_id)
            .fetch_one(pool)
            .await?
        };
        Ok(row)
    }

    pub async fn update_data(
        &self,
        pool: &PgPool,
        data: Option<Value>,
    ) -> AppResult<WebPushSubscription> {
        let errors = validation_errors(
            Some(&self.endpoint),
            Some(&self.key_p256dh),
            Some(&self.key_auth),
        );
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors
                    .into_iter()
                    .map(ValidationError::entry)
                    .collect::<Vec<_>>(),
            ));
        }

        let row = sqlx::query_as::<_, WebPushSubscription>(sqlx::AssertSqlSafe(format!(
            "UPDATE web_push_subscriptions SET data = $2, updated_at = now() \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(data.map(Json))
        .fetch_one(pool)
        .await?;
        Ok(row)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM web_push_subscriptions WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn pushable_for_notification(
        &self,
        pool: &PgPool,
        notification_type: &str,
        notification_account_id: i64,
        notification_from_account_id: i64,
    ) -> AppResult<bool> {
        let policy_allows = match policy(self.data_value()) {
            Policy::Allow => true,
            Policy::Deny => false,
            Policy::RecipientFollowsSender => {
                follows(pool, notification_account_id, notification_from_account_id).await?
            }
            Policy::SenderFollowsRecipient => {
                follows(pool, notification_from_account_id, notification_account_id).await?
            }
        };

        Ok(policy_allows && alert_enabled(self.data_value(), notification_type))
    }

    pub fn generate_unsubscribe_token(&self, secret_key_base: &str) -> String {
        self.generate_unsubscribe_token_at(secret_key_base, Utc::now())
    }

    pub fn generate_unsubscribe_token_at(
        &self,
        secret_key_base: &str,
        now: DateTime<Utc>,
    ) -> String {
        let expiry = now + UNSUBSCRIBE_TTL;
        let body = serde_json::json!({
            "_rails": {
                "data": [self.id],
                "exp": expiry.to_rfc3339_opts(SecondsFormat::Millis, true),
                "pur": UNSUBSCRIBE_PURPOSE,
            }
        });
        let encoded = encode_base64(
            serde_json::to_string(&body)
                .expect("JSON token envelope")
                .as_bytes(),
        );
        let digest = token_hmac(secret_key_base, encoded.as_bytes()).expect("OpenSSL token signer");
        format!("{encoded}--{}", crate::vendor::hex::lower(&digest))
    }

    pub async fn find_by_unsubscribe_token(
        pool: &PgPool,
        secret_key_base: &str,
        token: &str,
        now: DateTime<Utc>,
    ) -> AppResult<Option<WebPushSubscription>> {
        let Some(id) = unsubscribe_token_id(secret_key_base, token, now) else {
            return Ok(None);
        };
        let row = sqlx::query_as::<_, WebPushSubscription>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM web_push_subscriptions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?;
        Ok(row)
    }

    pub async fn unsubscribe_for(
        pool: &PgPool,
        application_id: i64,
        resource_owner_id: i64,
    ) -> AppResult<u64> {
        let token_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM oauth_access_tokens \
             WHERE application_id = $1 AND resource_owner_id = $2 AND revoked_at IS NULL",
        )
        .bind(application_id)
        .bind(resource_owner_id)
        .fetch_all(pool)
        .await?;

        let result =
            sqlx::query("DELETE FROM web_push_subscriptions WHERE access_token_id = ANY($1)")
                .bind(token_ids)
                .execute(pool)
                .await?;
        Ok(result.rows_affected())
    }
}

async fn association_exists(pool: &PgPool, table: &str, id: Option<i64>) -> AppResult<bool> {
    let Some(id) = id else {
        return Ok(false);
    };
    let query = format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = $1)");
    sqlx::query_scalar(sqlx::AssertSqlSafe(&*query))
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(AppError::from)
}

async fn follows(pool: &PgPool, account_id: i64, target_account_id: i64) -> AppResult<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM follows WHERE account_id = $1 AND target_account_id = $2)",
    )
    .bind(account_id)
    .bind(target_account_id)
    .fetch_one(pool)
    .await
    .map_err(AppError::from)
}

fn decode_webpush64(input: &str) -> Result<Vec<u8>, ()> {
    let mut input = input.as_bytes().to_vec();
    if !input.ends_with(b"=") && !input.len().is_multiple_of(4) {
        input.resize((input.len() + 3) & !3, b'=');
    }
    decode_base64(&input)
}

fn decode_base64(input: &[u8]) -> Result<Vec<u8>, ()> {
    if input.is_empty() || !input.len().is_multiple_of(4) {
        return Err(());
    }

    let mut output = Vec::with_capacity(input.len() / 4 * 3);
    for (index, group) in input.as_chunks::<4>().0.iter().enumerate() {
        let last = index + 1 == input.len() / 4;
        let a = base64_value(group[0]).ok_or(())?;
        let b = base64_value(group[1]).ok_or(())?;
        let c = if group[2] == b'=' {
            if !last || group[3] != b'=' || b & 0b1111 != 0 {
                return Err(());
            }
            None
        } else {
            Some(base64_value(group[2]).ok_or(())?)
        };
        let d = if group[3] == b'=' {
            if !last || c.is_some_and(|value| value & 0b11 != 0) {
                return Err(());
            }
            None
        } else {
            if c.is_none() {
                return Err(());
            }
            Some(base64_value(group[3]).ok_or(())?)
        };

        output.push((a << 2) | (b >> 4));
        if let Some(c) = c {
            output.push((b << 4) | (c >> 2));
            if let Some(d) = d {
                output.push((c << 6) | d);
            }
        }
    }
    Ok(output)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        output.push(ALPHABET[(group[0] >> 2) as usize] as char);
        output.push(
            ALPHABET[((group[0] & 0b11) << 4 | group.get(1).copied().unwrap_or(0) >> 4) as usize]
                as char,
        );
        match group.get(1) {
            None => output.push('='),
            Some(second) => {
                output.push(
                    ALPHABET[((second & 0b1111) << 2 | group.get(2).copied().unwrap_or(0) >> 6)
                        as usize] as char,
                );
                if let Some(third) = group.get(2) {
                    output.push(ALPHABET[(third & 0b11_1111) as usize] as char);
                } else {
                    output.push('=');
                }
            }
        }
    }
    output
}

fn token_hmac(secret_key_base: &str, data: &[u8]) -> Option<Vec<u8>> {
    let key = crate::vendor::key_generator::generate_key(
        secret_key_base.as_bytes(),
        UNSUBSCRIBE_SALT,
        65_536,
        MessageDigest::sha256(),
        64,
    );
    let key = PKey::hmac(&key).ok()?;
    let mut signer = Signer::new(MessageDigest::sha1(), &key).ok()?;
    signer.update(data).ok()?;
    signer.sign_to_vec().ok()
}

pub fn unsubscribe_token_id(secret_key_base: &str, token: &str, now: DateTime<Utc>) -> Option<i64> {
    let (encoded, supplied_digest) = token.rsplit_once("--")?;
    let digest = token_hmac(secret_key_base, encoded.as_bytes())?;
    let supplied_digest = decode_hex(supplied_digest)?;
    if supplied_digest.len() != digest.len() || !openssl::memcmp::eq(&supplied_digest, &digest) {
        return None;
    }

    let value: Value = serde_json::from_slice(&decode_base64(encoded.as_bytes()).ok()?).ok()?;
    let rail = value.get("_rails")?.as_object()?;
    if rail.get("pur")?.as_str()? != UNSUBSCRIBE_PURPOSE {
        return None;
    }
    let expires_at = DateTime::parse_from_rfc3339(rail.get("exp")?.as_str()?)
        .ok()?
        .with_timezone(&Utc);
    if now >= expires_at {
        return None;
    }
    rail.get("data")?.as_array()?.first()?.as_i64()
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    if !input.len().is_multiple_of(2) {
        return None;
    }
    input
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Some(hex_value(pair[0])? << 4 | hex_value(pair[1])?))
        .collect()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nil_data_allows_by_policy_but_disables_every_alert() {
        assert!(policy_allows(None, false, false));
        assert!(!alert_enabled(None, "mention"));
        assert!(!pushable(None, "mention", false, false));
    }

    #[test]
    fn unknown_policy_disallows_and_follow_policies_read_the_right_fact() {
        assert!(!policy_allows(
            Some(&json!({ "policy": "garbage" })),
            true,
            true
        ));
        assert!(policy_allows(
            Some(&json!({ "policy": "followed" })),
            true,
            false
        ));
        assert!(!policy_allows(
            Some(&json!({ "policy": "followed" })),
            false,
            true
        ));
        assert!(policy_allows(
            Some(&json!({ "policy": "follower" })),
            false,
            true
        ));
    }

    #[test]
    fn malformed_data_fails_closed_and_policy_short_circuits_alerts() {
        assert!(!pushable(Some(&json!([1, 2])), "mention", true, true));
        assert!(!alert_enabled(Some(&json!({ "alerts": "bad" })), "mention"));
        assert!(!pushable(
            Some(&json!({ "policy": "none", "alerts": "bad" })),
            "mention",
            true,
            true
        ));
    }

    #[test]
    fn zero_integer_is_false_but_zero_float_is_true() {
        assert!(!json_truthy(Some(&json!(0))));
        assert!(json_truthy(Some(&json!(0.0))));
    }
}
