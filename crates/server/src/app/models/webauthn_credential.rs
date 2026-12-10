use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const SIGN_COUNT_LIMIT: i128 = 1_i128 << 63;
pub const COLUMNS: &str =
    "id, created_at, external_id, nickname, public_key, sign_count, updated_at, user_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct WebauthnCredential {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub external_id: String,
    pub nickname: String,
    pub public_key: String,
    pub sign_count: i64,
    pub updated_at: NaiveDateTime,
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWebauthnCredential {
    pub external_id: Option<String>,
    pub nickname: Option<String>,
    pub public_key: Option<String>,
    pub sign_count: Option<i128>,
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebauthnCredentialChanges {
    pub external_id: Option<Option<String>>,
    pub nickname: Option<Option<String>>,
    pub public_key: Option<Option<String>>,
    pub sign_count: Option<Option<i128>>,
    pub user_id: Option<Option<i64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    ExternalBlank,
    PublicKeyBlank,
    NicknameBlank,
    SignCountBlank,
    ExternalTaken,
    NicknameTaken,
    SignCountNotNumber,
    SignCountNegative,
    SignCountTooLarge,
}

pub const MODEL_NAME: &str = "webauthn_credential";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::ExternalBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "external_id",
                "blank",
            ),
            Self::PublicKeyBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "public_key",
                "blank",
            ),
            Self::NicknameBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "nickname", "blank",
            ),
            Self::SignCountBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "sign_count",
                "blank",
            ),
            Self::ExternalTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "external_id",
                "taken",
            ),
            Self::NicknameTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "nickname", "taken",
            ),
            Self::SignCountNotNumber => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "sign_count",
                "not_a_number",
            ),
            Self::SignCountNegative => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "sign_count",
                "greater_than_or_equal_to",
            )
            .with("count", "0"),
            Self::SignCountTooLarge => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "sign_count",
                "less_than",
            )
            .with("count", SIGN_COUNT_LIMIT.to_string()),
        }
    }
}

pub fn validation_errors(
    external_id: Option<&str>,
    public_key: Option<&str>,
    nickname: Option<&str>,
    sign_count: Option<i128>,
    external_taken: bool,
    nickname_taken: bool,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if external_id.is_none_or(is_blank) {
        errors.push(ValidationError::ExternalBlank);
    }
    if public_key.is_none_or(is_blank) {
        errors.push(ValidationError::PublicKeyBlank);
    }
    if nickname.is_none_or(is_blank) {
        errors.push(ValidationError::NicknameBlank);
    }
    if sign_count.is_none() {
        errors.push(ValidationError::SignCountBlank);
    }
    if external_taken {
        errors.push(ValidationError::ExternalTaken);
    }
    if nickname_taken {
        errors.push(ValidationError::NicknameTaken);
    }
    match sign_count {
        None => errors.push(ValidationError::SignCountNotNumber),
        Some(value) if value < 0 => errors.push(ValidationError::SignCountNegative),
        Some(value) if value >= SIGN_COUNT_LIMIT => errors.push(ValidationError::SignCountTooLarge),
        Some(_) => {}
    }
    errors
}

async fn validate(
    pool: &PgPool,
    excluded_id: Option<i64>,
    external_id: Option<&str>,
    public_key: Option<&str>,
    nickname: Option<&str>,
    sign_count: Option<i128>,
    user_id: Option<i64>,
) -> AppResult<()> {
    let external_taken: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM webauthn_credentials WHERE external_id=$1 \
         AND ($2::bigint IS NULL OR id<>$2))",
    )
    .bind(external_id)
    .bind(excluded_id)
    .fetch_one(pool)
    .await?;
    let nickname_taken: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM webauthn_credentials WHERE nickname=$1 \
         AND user_id IS NOT DISTINCT FROM $2 AND ($3::bigint IS NULL OR id<>$3))",
    )
    .bind(nickname)
    .bind(user_id)
    .bind(excluded_id)
    .fetch_one(pool)
    .await?;
    let errors = validation_errors(
        external_id,
        public_key,
        nickname,
        sign_count,
        external_taken,
        nickname_taken,
    );
    if errors.is_empty() {
        Ok(())
    } else {
        Err(AppError::Validation(
            errors
                .iter()
                .copied()
                .map(ValidationError::message)
                .collect::<Vec<_>>()
                .join(", "),
        ))
    }
}

impl WebauthnCredential {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM webauthn_credentials WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_user(pool: &PgPool, user_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM webauthn_credentials WHERE user_id=$1 ORDER BY id ASC"
        )))
        .bind(user_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, new: NewWebauthnCredential) -> AppResult<Self> {
        validate(
            pool,
            None,
            new.external_id.as_deref(),
            new.public_key.as_deref(),
            new.nickname.as_deref(),
            new.sign_count,
            new.user_id,
        )
        .await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO webauthn_credentials \
             (external_id,nickname,public_key,sign_count,user_id,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.external_id)
        .bind(new.nickname)
        .bind(new.public_key)
        .bind(new.sign_count.unwrap() as i64)
        .bind(new.user_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: WebauthnCredentialChanges,
    ) -> AppResult<Self> {
        let external_id = changes
            .external_id
            .unwrap_or_else(|| Some(self.external_id.clone()));
        let nickname = changes
            .nickname
            .unwrap_or_else(|| Some(self.nickname.clone()));
        let public_key = changes
            .public_key
            .unwrap_or_else(|| Some(self.public_key.clone()));
        let sign_count = changes
            .sign_count
            .unwrap_or(Some(i128::from(self.sign_count)));
        let user_id = changes.user_id.unwrap_or(self.user_id);
        validate(
            pool,
            Some(self.id),
            external_id.as_deref(),
            public_key.as_deref(),
            nickname.as_deref(),
            sign_count,
            user_id,
        )
        .await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE webauthn_credentials SET external_id=$2,nickname=$3,public_key=$4,\
             sign_count=$5,user_id=$6,updated_at=(now() AT TIME ZONE 'UTC') \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(external_id)
        .bind(nickname)
        .bind(public_key)
        .bind(sign_count.unwrap() as i64)
        .bind(user_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM webauthn_credentials WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
