use chrono::NaiveDateTime;
use indexmap::IndexMap;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::domain_block::domain_variants;
use crate::models::preview_card::Provider;

pub const ICON_MIME_TYPES: [&str; 3] = ["image/x-icon", "image/vnd.microsoft.icon", "image/png"];
pub const LIMIT: i64 = 1_048_576;
pub const COLUMNS: &str = "id, domain, icon_content_type, icon_file_name, icon_file_size, \
    icon_updated_at, requested_review_at, reviewed_at, trendable, created_at, updated_at";

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct PreviewCardProvider {
    pub id: i64,
    pub domain: String,
    pub icon_content_type: Option<String>,
    pub icon_file_name: Option<String>,
    pub icon_file_size: Option<i64>,
    pub icon_updated_at: Option<NaiveDateTime>,
    pub requested_review_at: Option<NaiveDateTime>,
    pub reviewed_at: Option<NaiveDateTime>,
    pub trendable: Option<bool>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const MODEL_NAME: &str = "preview_card_provider";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub enum ValidationError {
    DomainBlank,
    DomainInvalid,
    DomainTaken,
    IconContentType,
    IconFileSize,
}

impl ValidationError {
    pub fn entry(&self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::DomainBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "blank",
            ),
            Self::DomainInvalid => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "invalid",
            ),
            Self::DomainTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "taken",
            ),
            Self::IconContentType => crate::app::lib::validation_error_formatter::Entry::literal(
                MODEL_NAME,
                "icon",
                "invalid",
                "has an invalid content type",
            ),
            Self::IconFileSize => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "icon",
                "less_than",
            )
            .human_size(LIMIT),
        }
    }

    pub fn message(&self) -> String {
        self.entry()
            .full_message(&crate::app::lib::validation_error_formatter::current_locale())
    }
}

impl PreviewCardProvider {
    pub fn icon_attachment(&self) -> crate::support::paperclip::attachment::Attachment {
        let mut styles = IndexMap::new();
        styles.insert(
            "static".to_owned(),
            crate::support::paperclip::attachment::Style {
                format: Some("png".to_owned()),
                ..crate::support::paperclip::attachment::Style::default()
            },
        );
        crate::support::paperclip::attachment::Attachment {
            class_name: "PreviewCardProvider".to_owned(),
            name: "icon".to_owned(),
            id: crate::support::paperclip::attachment::Id::Integer(self.id),
            to_param: Some(self.id.to_string()),
            local: None,
            storage_schema_version: 0,
            original_filename: self.icon_file_name.clone(),
            content_type: self.icon_content_type.clone(),
            updated_at: self
                .icon_updated_at
                .map(|stamp| stamp.and_utc().timestamp()),
            fingerprint: None,
            styles,
            default_style: "original".to_owned(),
        }
    }

    pub fn facts(&self) -> Provider {
        Provider {
            trendable: self.trendable,
            reviewed_at: self.reviewed_at.map(|time| time.and_utc().timestamp()),
            requested_review_at: self
                .requested_review_at
                .map(|time| time.and_utc().timestamp()),
        }
    }

    pub fn requires_review(&self) -> bool {
        self.reviewed_at.is_none()
    }

    pub fn is_reviewed(&self) -> bool {
        self.reviewed_at.is_some()
    }

    pub fn requested_review(&self) -> bool {
        self.requested_review_at.is_some()
    }

    pub fn requires_review_notification(&self) -> bool {
        self.requires_review() && !self.requested_review()
    }

    pub fn validate_icon(content_type: Option<&str>, size: Option<i64>) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if content_type.is_some_and(|value| !ICON_MIME_TYPES.contains(&value)) {
            errors.push(ValidationError::IconContentType);
        }
        if size.is_some_and(|value| value >= LIMIT) {
            errors.push(ValidationError::IconFileSize);
        }
        errors
    }

    pub async fn create(pool: &PgPool, domain: &str) -> AppResult<Result<Self, ValidationError>> {
        let normalized = match crate::models::domain_allow::normalize_and_validate(Some(domain)) {
            Ok(value) => value,
            Err(crate::models::domain_allow::Error::DomainBlank) => {
                return Ok(Err(ValidationError::DomainBlank));
            }
            Err(_) => return Ok(Err(ValidationError::DomainInvalid)),
        };
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO preview_card_providers (domain,created_at,updated_at) \
             VALUES ($1,now(),now()) ON CONFLICT (domain) DO NOTHING RETURNING {COLUMNS}"
        )))
        .bind(normalized)
        .fetch_optional(pool)
        .await?;
        Ok(row.ok_or(ValidationError::DomainTaken))
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_providers WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn matching_domain(pool: &PgPool, domain: Option<&str>) -> AppResult<Option<Self>> {
        let variants = domain_variants(domain.unwrap_or_default());
        if variants.is_empty() {
            return Ok(None);
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_providers WHERE domain=ANY($1) \
             ORDER BY char_length(domain) DESC LIMIT 1"
        )))
        .bind(variants)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn update_review(
        &self,
        pool: &PgPool,
        trendable: bool,
        reviewed_at: NaiveDateTime,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE preview_card_providers SET trendable=$2,reviewed_at=$3,updated_at=$3 \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(trendable)
        .bind(reviewed_at)
        .fetch_one(pool)
        .await?)
    }

    pub async fn trendable(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "trendable=TRUE").await
    }

    pub async fn reviewed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "reviewed_at IS NOT NULL").await
    }

    pub async fn unreviewed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "reviewed_at IS NULL").await
    }

    async fn scope(pool: &PgPool, predicate: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM preview_card_providers WHERE {predicate}"
        )))
        .fetch_all(pool)
        .await?)
    }
}

pub async fn paginated_by_id(
    pool: &PgPool,
    limit: i64,
    cursor: crate::models::paginable::Cursor,
) -> AppResult<Vec<PreviewCardProvider>> {
    let page = crate::models::paginable::to_a_paginated_by_id(limit, cursor, 1);
    let sql = format!(
        "SELECT {COLUMNS} FROM preview_card_providers WHERE TRUE{}",
        page.sql
    );
    let mut query = sqlx::query_as::<_, PreviewCardProvider>(sqlx::AssertSqlSafe(&*sql));
    for bind in &page.binds {
        query = query.bind(bind);
    }
    let mut rows = query.fetch_all(pool).await?;
    if page.reverse_after_fetch {
        rows.reverse();
    }
    Ok(rows)
}
