use crate::models::concerns::attachmentable::Storage;
use crate::support::paperclip::attachment::{Attachment, Id, Style};
use crate::support::paperclip::write;
use crate::vendor::addressable_uri::Uri;
use crate::vendor::ruby_string::is_blank;
use indexmap::IndexMap;

pub const IMAGE_MIME_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

pub const LIMIT: usize = 8 * 1024 * 1024;

pub const URL_CHARACTER_LIMIT: usize = 2692;

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
    #[error(transparent)]
    Paperclip(#[from] write::Error),
    #[error("attachment validation failed: {0:?}")]
    Attachment(crate::models::concerns::attachmentable::Error),
}

impl From<crate::models::concerns::attachmentable::Error> for UploadError {
    fn from(value: crate::models::concerns::attachmentable::Error) -> Self {
        Self::Attachment(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Link,
    Photo,
    Video,
    Rich,
}

impl Type {
    pub fn as_i32(self) -> i32 {
        match self {
            Type::Link => 0,
            Type::Photo => 1,
            Type::Video => 2,
            Type::Rich => 3,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        Some(match value {
            0 => Type::Link,
            1 => Type::Photo,
            2 => Type::Video,
            3 => Type::Rich,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Type::Link => "link",
            Type::Photo => "photo",
            Type::Video => "video",
            Type::Rich => "rich",
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "link" => Some(Type::Link),
            "photo" => Some(Type::Photo),
            "video" => Some(Type::Video),
            "rich" => Some(Type::Rich),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkType {
    Unknown,
    Article,
}

impl LinkType {
    pub fn as_i32(self) -> i32 {
        match self {
            LinkType::Unknown => 0,
            LinkType::Article => 1,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        Some(match value {
            0 => LinkType::Unknown,
            1 => LinkType::Article,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            LinkType::Unknown => "unknown",
            LinkType::Article => "article",
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "unknown" => Some(LinkType::Unknown),
            "article" => Some(LinkType::Article),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Provider {
    pub trendable: Option<bool>,
    pub reviewed_at: Option<i64>,
    pub requested_review_at: Option<i64>,
}

impl Provider {
    pub fn trendable_query(&self) -> bool {
        self.trendable.unwrap_or(false)
    }

    pub fn requires_review(&self) -> bool {
        crate::models::reviewable::requires_review(self.reviewed_at)
    }

    pub fn requires_review_notification(&self) -> bool {
        crate::models::reviewable::requires_review_notification(
            self.reviewed_at,
            self.requested_review_at,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TrendFacts<'a> {
    pub card_type: Type,
    pub link_type: LinkType,
    pub title: &'a str,
    pub description: &'a str,
    pub has_image: bool,
    pub provider_name: &'a str,
}

pub fn appropriate_for_trends(facts: &TrendFacts) -> bool {
    facts.card_type == Type::Link
        && facts.link_type == LinkType::Article
        && !is_blank(facts.title)
        && !is_blank(facts.description)
        && facts.has_image
        && !is_blank(facts.provider_name)
}

pub fn trendable(card_trendable: Option<bool>, provider: Option<&Provider>) -> Option<bool> {
    match card_trendable {
        Some(value) => Some(value),
        None => provider.map(Provider::trendable_query),
    }
}

pub fn requires_review(card_trendable: Option<bool>, provider: Option<&Provider>) -> bool {
    card_trendable.is_none() && provider.is_none_or(Provider::requires_review)
}

pub fn requires_review_notification(
    card_trendable: Option<bool>,
    provider: Option<&Provider>,
) -> bool {
    card_trendable.is_none() && provider.is_none_or(Provider::requires_review_notification)
}

pub fn missing_image(
    width: Option<i64>,
    height: Option<i64>,
    image_file_name: Option<&str>,
) -> bool {
    width.is_some() && height.is_some() && image_file_name.is_none_or(is_blank)
}

pub fn is_local() -> bool {
    false
}

pub fn domain(url: &str) -> Option<String> {
    Uri::parse_str(url).ok()?.normalized_host()
}

use chrono::NaiveDateTime;
use sqlx::PgPool;

pub use super::preview_card_provider::PreviewCardProvider;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct PreviewCard {
    pub id: i64,
    pub author_account_id: Option<i64>,
    pub author_name: String,
    pub author_url: String,
    pub blurhash: Option<String>,
    pub created_at: NaiveDateTime,
    pub description: String,
    pub embed_url: String,
    pub height: i32,
    pub html: String,
    pub image_content_type: Option<String>,
    pub image_description: String,
    pub image_file_name: Option<String>,
    pub image_file_size: Option<i32>,
    pub image_storage_schema_version: Option<i32>,
    pub image_updated_at: Option<NaiveDateTime>,
    pub language: Option<String>,
    pub link_type: Option<i32>,
    pub max_score: Option<f64>,
    pub max_score_at: Option<NaiveDateTime>,
    pub provider_name: String,
    pub provider_url: String,
    pub published_at: Option<NaiveDateTime>,
    pub title: String,
    pub trendable: Option<bool>,
    #[sqlx(rename = "type")]
    #[serde(rename = "type")]
    pub card_type: i32,
    pub unverified_author_account_id: Option<i64>,
    pub updated_at: NaiveDateTime,
    pub url: String,
    pub width: i32,
}

pub const CARD_COLUMNS: &str = "id, author_account_id, author_name, author_url, \
    blurhash, created_at, description, embed_url, height, html, image_content_type, \
    image_description, image_file_name, image_file_size, image_storage_schema_version, \
    image_updated_at, language, link_type, max_score, max_score_at, provider_name, \
    provider_url, published_at, title, trendable, type, unverified_author_account_id, \
    updated_at, url, width";

pub const QUALIFIED_CARD_COLUMNS: &str = "preview_cards.id, preview_cards.author_account_id, \
    preview_cards.author_name, preview_cards.author_url, preview_cards.blurhash, \
    preview_cards.created_at, preview_cards.description, preview_cards.embed_url, \
    preview_cards.height, preview_cards.html, preview_cards.image_content_type, \
    preview_cards.image_description, preview_cards.image_file_name, preview_cards.image_file_size, \
    preview_cards.image_storage_schema_version, preview_cards.image_updated_at, \
    preview_cards.language, preview_cards.link_type, preview_cards.max_score, \
    preview_cards.max_score_at, preview_cards.provider_name, preview_cards.provider_url, \
    preview_cards.published_at, preview_cards.title, preview_cards.trendable, preview_cards.type, \
    preview_cards.unverified_author_account_id, preview_cards.updated_at, preview_cards.url, \
    preview_cards.width";

#[derive(Debug, Clone)]
pub struct NewPreviewCard {
    pub url: String,
    pub title: String,
    pub description: String,
    pub card_type: Type,
    pub link_type: Option<LinkType>,
    pub author_name: String,
    pub author_url: String,
    pub author_account_id: Option<i64>,
    pub unverified_author_account_id: Option<i64>,
    pub provider_name: String,
    pub provider_url: String,
    pub html: String,
    pub embed_url: String,
    pub width: i32,
    pub height: i32,
    pub image: Option<ImageAttachment>,
    pub image_description: String,
    pub language: Option<String>,
    pub published_at: Option<NaiveDateTime>,
    pub trendable: Option<bool>,
}

impl NewPreviewCard {
    pub fn link(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: String::new(),
            description: String::new(),
            card_type: Type::Link,
            link_type: None,
            author_name: String::new(),
            author_url: String::new(),
            author_account_id: None,
            unverified_author_account_id: None,
            provider_name: String::new(),
            provider_url: String::new(),
            html: String::new(),
            embed_url: String::new(),
            width: 0,
            height: 0,
            image: None,
            image_description: String::new(),
            language: None,
            published_at: None,
            trendable: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImageAttachment {
    pub file_name: String,
    pub content_type: String,
    pub file_size: i32,
    pub storage_schema_version: Option<i32>,
    pub updated_at: Option<NaiveDateTime>,
    pub blurhash: Option<String>,
    pub dimensions: Option<(i32, i32)>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Author {
    pub name: String,
    pub url: String,
    pub account_id: Option<i64>,
}

impl PreviewCard {
    pub fn image_attachment(&self) -> Attachment {
        self.attachment_for(
            self.image_file_name.as_deref(),
            self.image_content_type.as_deref(),
            self.image_updated_at
                .map(|stamp| stamp.and_utc().timestamp()),
            self.image_storage_schema_version.unwrap_or(0),
        )
    }

    fn attachment_for(
        &self,
        file_name: Option<&str>,
        content_type: Option<&str>,
        updated_at: Option<i64>,
        storage_schema_version: i32,
    ) -> Attachment {
        let mut styles = IndexMap::new();
        styles.insert(
            "original".to_owned(),
            Style {
                format: (content_type == Some("image/gif")).then(|| "jpg".to_owned()),
                pixels: Some(230_400),
                blurhash: true,
                ..Style::default()
            },
        );
        Attachment {
            class_name: "PreviewCard".to_owned(),
            name: "image".to_owned(),
            id: Id::Integer(self.id),
            to_param: Some(self.id.to_string()),
            local: Some(false),
            storage_schema_version,
            original_filename: file_name.map(str::to_owned),
            content_type: content_type.map(str::to_owned),
            updated_at,
            fingerprint: None,
            styles,
            default_style: "original".to_owned(),
        }
    }

    pub fn card_type(&self) -> Option<Type> {
        Type::from_i32(self.card_type)
    }

    pub fn link_type(&self) -> Option<LinkType> {
        self.link_type.and_then(LinkType::from_i32)
    }

    pub fn original_url<'a>(&'a self, original_url: Option<&'a str>) -> &'a str {
        original_url.unwrap_or(&self.url)
    }

    pub fn is_local(&self) -> bool {
        false
    }

    pub fn is_missing_image(&self) -> bool {
        missing_image(
            Some(i64::from(self.width)),
            Some(i64::from(self.height)),
            self.image_file_name.as_deref(),
        )
    }

    pub fn is_appropriate_for_trends(&self) -> bool {
        appropriate_for_trends(&TrendFacts {
            card_type: self.card_type().unwrap_or(Type::Link),
            link_type: self.link_type().unwrap_or(LinkType::Unknown),
            title: &self.title,
            description: &self.description,
            has_image: self.image_file_name.is_some(),
            provider_name: &self.provider_name,
        })
    }

    pub fn is_decaying(&self, now: i64, max_score_cooldown: i64) -> bool {
        const DAY: i64 = 86_400;
        self.max_score_at
            .map(|time| time.and_utc().timestamp())
            .is_some_and(|time| time >= now - max_score_cooldown && time < now - DAY)
    }

    pub fn history(&self) -> crate::models::trends_history::History {
        crate::models::trends_history::History::new("links", self.id)
    }

    pub fn authors(&self) -> Vec<Author> {
        if is_blank(&self.author_name)
            && is_blank(&self.author_url)
            && self.author_account_id.is_none()
        {
            Vec::new()
        } else {
            vec![Author {
                name: self.author_name.clone(),
                url: self.author_url.clone(),
                account_id: self.author_account_id,
            }]
        }
    }

    pub async fn provider(&self, pool: &PgPool) -> AppResult<Option<PreviewCardProvider>> {
        PreviewCardProvider::matching_domain(pool, domain(&self.url).as_deref()).await
    }

    pub async fn trend(
        &self,
        pool: &PgPool,
    ) -> AppResult<Option<super::preview_card_trend::PreviewCardTrend>> {
        super::preview_card_trend::PreviewCardTrend::find_by_preview_card(pool, self.id).await
    }

    pub async fn set_trendable(&self, pool: &PgPool, trendable: bool) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE preview_cards SET trendable = , updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id =  RETURNING {CARD_COLUMNS}"
        )))
        .bind(self.id)
        .bind(trendable)
        .fetch_one(pool)
        .await?)
    }

    pub async fn is_trendable(&self, pool: &PgPool) -> AppResult<Option<bool>> {
        let provider = self.provider(pool).await?;
        Ok(trendable(
            self.trendable,
            provider.as_ref().map(|provider| provider.facts()).as_ref(),
        ))
    }

    pub async fn requires_review(&self, pool: &PgPool) -> AppResult<bool> {
        let provider = self.provider(pool).await?;
        Ok(requires_review(
            self.trendable,
            provider.as_ref().map(|provider| provider.facts()).as_ref(),
        ))
    }

    pub async fn requires_review_notification(&self, pool: &PgPool) -> AppResult<bool> {
        let provider = self.provider(pool).await?;
        Ok(requires_review_notification(
            self.trendable,
            provider.as_ref().map(|provider| provider.facts()).as_ref(),
        ))
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {CARD_COLUMNS} FROM preview_cards WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn cached(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {CARD_COLUMNS} FROM preview_cards \
             WHERE image_file_name IS NOT NULL AND image_file_name <> ''"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn status_ids(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT status_id FROM preview_cards_statuses WHERE preview_card_id = $1",
        )
        .bind(self.id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, card: NewPreviewCard) -> AppResult<Self> {
        validate_new(pool, &card).await?;
        insert(pool, card).await
    }

    pub async fn find_by_url(pool: &PgPool, url: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {CARD_COLUMNS} FROM preview_cards WHERE url = $1"
        )))
        .bind(url)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn save_with_optional_image(pool: &PgPool, card: NewPreviewCard) -> AppResult<Self> {
        match upsert(pool, card.clone()).await {
            Ok(saved) => Ok(saved),
            Err(AppError::Validation(_)) => {
                let mut without_image = card;
                without_image.image = None;
                upsert(pool, without_image).await
            }
            Err(error) => Err(error),
        }
    }

    pub async fn create_with_optional_image(
        pool: &PgPool,
        card: NewPreviewCard,
    ) -> AppResult<Self> {
        match Self::create(pool, card.clone()).await {
            Ok(card) => Ok(card),
            Err(AppError::Validation(_)) => {
                let mut without_image = card;
                without_image.image = None;
                Self::create(pool, without_image).await
            }
            Err(error) => Err(error),
        }
    }

    pub async fn create_from_upload(
        pool: &PgPool,
        card: NewPreviewCard,
        source: &std::path::Path,
        original_file_name: &str,
        claimed_content_type: &str,
        storage: &Storage<'_>,
    ) -> Result<Self, UploadError> {
        let mut card = card;
        let (options, store) = (storage.options, storage.store);
        let prepared = crate::models::concerns::attachmentable::prepare_attachment_detached(
            source,
            original_file_name,
            claimed_content_type,
            false,
        )
        .await?;
        card.image = Some(ImageAttachment {
            file_name: prepared.file_name,
            content_type: prepared.content_type,
            file_size: prepared.file_size,
            storage_schema_version: Some(1),
            updated_at: Some(chrono::Utc::now().naive_utc()),
            blurhash: None,
            dimensions: prepared
                .dimensions
                .map(|(width, height)| (width as i32, height as i32)),
        });
        let mut row = Self::create_with_optional_image(pool, card).await?;
        if row.image_file_name.is_none() {
            return Ok(row);
        }
        let attachment = row.image_attachment();
        let processed = write::process_detached(&attachment, source).await?;
        if let Err(error) = write::save(&attachment, options, &processed, store).await {
            row = sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
                "UPDATE preview_cards SET image_content_type=NULL,image_file_name=NULL,\
                 image_file_size=NULL,image_updated_at=NULL,blurhash=NULL,updated_at=now() \
                 WHERE id=$1 RETURNING {CARD_COLUMNS}"
            )))
            .bind(row.id)
            .fetch_one(pool)
            .await
            .map_err(crate::error::AppError::from)?;
            tracing::debug!(
                ?error,
                card_id = row.id,
                "optional preview-card image rejected"
            );
            return Ok(row);
        }
        let dimensions = match processed.files.get("original") {
            Some(path) => {
                crate::models::concerns::attachmentable::fast_image_size_detached(path).await
            }
            None => None,
        };
        row = sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
            "UPDATE preview_cards SET blurhash=$2,\
             width=CASE WHEN type=0 THEN COALESCE($3,width) ELSE width END,\
             height=CASE WHEN type=0 THEN COALESCE($4,height) ELSE height END,updated_at=now() \
             WHERE id=$1 RETURNING {CARD_COLUMNS}"
        )))
        .bind(row.id)
        .bind(processed.blurhash)
        .bind(dimensions.map(|value| value.0 as i32))
        .bind(dimensions.map(|value| value.1 as i32))
        .fetch_one(pool)
        .await
        .map_err(crate::error::AppError::from)?;
        Ok(row)
    }

    pub async fn download_image(
        &self,
        pool: &PgPool,
        url: Option<&str>,
        storage: &Storage<'_>,
        fetch: crate::models::concerns::remotable::Fetch<'_>,
    ) -> Result<Self, UploadError> {
        use crate::models::concerns::remotable;

        let outcome = remotable::download(url, LIMIT, true, fetch).await;
        match &outcome {
            remotable::Outcome::Skipped(_) => Ok(self.clone()),
            remotable::Outcome::Downloaded(staged) => {
                let staging = tempfile::tempdir().map_err(write::Error::Io)?;
                let path = staging.path().join(&staged.original_filename);
                tokio::fs::write(&path, &staged.bytes)
                    .await
                    .map_err(write::Error::Io)?;
                let detected =
                    crate::support::paperclip::content_type_detector::detect_detached(&path).await;
                if !IMAGE_MIME_TYPES.contains(&detected.as_str()) || staged.size >= LIMIT {
                    return self.clear_image(pool, storage).await;
                }
                let prepared =
                    match crate::models::concerns::attachmentable::prepare_attachment_detached(
                        &path,
                        &staged.original_filename,
                        &detected,
                        false,
                    )
                    .await
                    {
                        Ok(prepared) => prepared,
                        Err(crate::models::concerns::attachmentable::Error::SpoofedMediaType) => {
                            return self.clear_image(pool, storage).await;
                        }
                        Err(error) => return Err(error.into()),
                    };
                match self.replace_image(pool, storage, &path, prepared).await {
                    Ok(card) => Ok(card),
                    Err(UploadError::Paperclip(_)) => self.clear_image(pool, storage).await,
                    Err(error) => Err(error),
                }
            }
            remotable::Outcome::Rescued(_) | remotable::Outcome::Raised(_)
                if self
                    .image_file_name
                    .as_deref()
                    .is_some_and(|name| !is_blank(name)) =>
            {
                self.clear_image(pool, storage).await
            }
            remotable::Outcome::Rescued(_) | remotable::Outcome::Raised(_) => Ok(self.clone()),
        }
    }

    async fn replace_image(
        &self,
        pool: &PgPool,
        storage: &Storage<'_>,
        source: &std::path::Path,
        prepared: crate::models::concerns::attachmentable::PreparedAttachment,
    ) -> Result<Self, UploadError> {
        let old_attachment = self.image_attachment();
        let now = chrono::Utc::now().timestamp();
        let attachment = self.attachment_for(
            Some(&prepared.file_name),
            Some(&prepared.content_type),
            Some(now),
            1,
        );

        let processed = write::process_detached(&attachment, source).await?;

        let updated = sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
            "UPDATE preview_cards SET image_content_type=$2, image_file_name=$3, \
             image_file_size=$4, image_storage_schema_version=1, image_updated_at=to_timestamp($5), \
             updated_at=now() WHERE id=$1 RETURNING {CARD_COLUMNS}"
        )))
        .bind(self.id)
        .bind(&prepared.content_type)
        .bind(&prepared.file_name)
        .bind(prepared.file_size)
        .bind(now)
        .fetch_one(pool)
        .await
        .map_err(crate::error::AppError::from)?;

        write::save(&attachment, storage.options, &processed, storage.store).await?;
        let _ = write::destroy(&old_attachment, storage.options, storage.store).await;

        let dimensions = match processed.files.get("original") {
            Some(path) => {
                crate::models::concerns::attachmentable::fast_image_size_detached(path).await
            }
            None => None,
        };
        Ok(
            sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
                "UPDATE preview_cards SET blurhash=$2,\
             width=CASE WHEN type=0 THEN COALESCE($3,width) ELSE width END,\
             height=CASE WHEN type=0 THEN COALESCE($4,height) ELSE height END,updated_at=now() \
             WHERE id=$1 RETURNING {CARD_COLUMNS}"
            )))
            .bind(updated.id)
            .bind(processed.blurhash)
            .bind(dimensions.map(|value| value.0 as i32))
            .bind(dimensions.map(|value| value.1 as i32))
            .fetch_one(pool)
            .await
            .map_err(crate::error::AppError::from)?,
        )
    }

    pub async fn clear_image(
        &self,
        pool: &PgPool,
        storage: &Storage<'_>,
    ) -> Result<Self, UploadError> {
        let _ = write::destroy(&self.image_attachment(), storage.options, storage.store).await;
        Ok(
            sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
                "UPDATE preview_cards SET image_content_type=NULL, image_file_name=NULL, \
             image_file_size=NULL, image_updated_at=NULL, blurhash=NULL, updated_at=now() \
             WHERE id=$1 RETURNING {CARD_COLUMNS}"
            )))
            .bind(self.id)
            .fetch_one(pool)
            .await
            .map_err(crate::error::AppError::from)?,
        )
    }

    pub async fn destroy(&self, pool: &PgPool, storage: &Storage<'_>) -> Result<(), UploadError> {
        let mut transaction = pool.begin().await.map_err(crate::error::AppError::from)?;
        sqlx::query("DELETE FROM preview_cards_statuses WHERE preview_card_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::error::AppError::from)?;
        sqlx::query("DELETE FROM preview_card_trends WHERE preview_card_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::error::AppError::from)?;
        sqlx::query("DELETE FROM preview_cards WHERE id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await
            .map_err(crate::error::AppError::from)?;
        transaction
            .commit()
            .await
            .map_err(crate::error::AppError::from)?;
        write::destroy(&self.image_attachment(), storage.options, storage.store).await?;
        Ok(())
    }
}

pub const MODEL_NAME: &str = "preview_card";

use crate::app::lib::validation_error_formatter::Entry;

pub fn validation_entries(
    url: &str,
    url_taken: bool,
    image_content_type: Option<&str>,
    image_file_size: Option<i64>,
) -> Vec<Entry> {
    let mut errors = Vec::new();
    if is_blank(url) {
        errors.push(Entry::new(MODEL_NAME, "url", "blank"));
    }
    if url_taken {
        errors.push(Entry::new(MODEL_NAME, "url", "taken"));
    }
    if !crate::validators::url::is_compliant(url) {
        errors.push(Entry::new(MODEL_NAME, "url", "invalid"));
    }
    if url.chars().count() > URL_CHARACTER_LIMIT {
        errors.push(Entry::new(MODEL_NAME, "url", "too_long").counting(URL_CHARACTER_LIMIT as i64));
    }
    if image_content_type.is_some_and(|content_type| !IMAGE_MIME_TYPES.contains(&content_type)) {
        errors.extend(crate::models::media_attachment::content_type_entries(
            MODEL_NAME, "image",
        ));
    }
    if image_file_size.is_some_and(|size| size >= LIMIT as i64) {
        errors.extend(crate::models::media_attachment::file_size_entries(
            MODEL_NAME,
            "image",
            LIMIT as i64,
        ));
    }
    errors
}

pub fn validation_messages(
    locale: &str,
    url: &str,
    url_taken: bool,
    image_content_type: Option<&str>,
    image_file_size: Option<i64>,
) -> Vec<String> {
    validation_entries(url, url_taken, image_content_type, image_file_size)
        .iter()
        .map(|entry| entry.full_message(locale))
        .collect()
}

async fn validate_new(pool: &PgPool, card: &NewPreviewCard) -> AppResult<()> {
    let taken: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM preview_cards WHERE url = $1)")
            .bind(&card.url)
            .fetch_one(pool)
            .await?;
    let errors = validation_entries(
        &card.url,
        taken,
        card.image.as_ref().map(|image| image.content_type.as_str()),
        card.image.as_ref().map(|image| i64::from(image.file_size)),
    );
    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

async fn upsert(pool: &PgPool, card: NewPreviewCard) -> AppResult<PreviewCard> {
    let exists = PreviewCard::find_by_url(pool, &card.url).await?.is_some();
    let errors = validation_entries(
        &card.url,
        false,
        card.image.as_ref().map(|image| image.content_type.as_str()),
        card.image.as_ref().map(|image| i64::from(image.file_size)),
    );
    if !errors.is_empty() {
        return Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ));
    }
    if !exists {
        return insert(pool, card).await;
    }
    update_by_url(pool, card).await
}

async fn update_by_url(pool: &PgPool, mut card: NewPreviewCard) -> AppResult<PreviewCard> {
    if card.card_type == Type::Link {
        if let Some((width, height)) = card.image.as_ref().and_then(|image| image.dimensions) {
            card.width = width;
            card.height = height;
        }
    }
    let image = card.image.as_ref();
    Ok(
        sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
            "UPDATE preview_cards SET \
            author_account_id = $1, author_name = $2, author_url = $3, blurhash = $4, \
            description = $5, embed_url = $6, height = $7, html = $8, \
            image_content_type = $9, image_description = $10, image_file_name = $11, \
            image_file_size = $12, image_storage_schema_version = $13, image_updated_at = $14, \
            language = $15, link_type = $16, provider_name = $17, provider_url = $18, \
            published_at = $19, title = $20, trendable = $21, type = $22, \
            unverified_author_account_id = $23, width = $25, updated_at = now() \
         WHERE url = $24 RETURNING {CARD_COLUMNS}"
        )))
        .bind(card.author_account_id)
        .bind(card.author_name)
        .bind(card.author_url)
        .bind(image.and_then(|image| image.blurhash.clone()))
        .bind(card.description)
        .bind(card.embed_url)
        .bind(card.height)
        .bind(card.html)
        .bind(image.map(|image| image.content_type.clone()))
        .bind(card.image_description)
        .bind(image.map(|image| image.file_name.clone()))
        .bind(image.map(|image| image.file_size))
        .bind(image.and_then(|image| image.storage_schema_version))
        .bind(image.and_then(|image| image.updated_at))
        .bind(card.language)
        .bind(card.link_type.map(LinkType::as_i32))
        .bind(card.provider_name)
        .bind(card.provider_url)
        .bind(card.published_at)
        .bind(card.title)
        .bind(card.trendable)
        .bind(card.card_type.as_i32())
        .bind(card.unverified_author_account_id)
        .bind(card.url)
        .bind(card.width)
        .fetch_one(pool)
        .await?,
    )
}

async fn insert(pool: &PgPool, mut card: NewPreviewCard) -> AppResult<PreviewCard> {
    if card.card_type == Type::Link {
        if let Some((width, height)) = card.image.as_ref().and_then(|image| image.dimensions) {
            card.width = width;
            card.height = height;
        }
    }
    let image = card.image.as_ref();
    Ok(
        sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO preview_cards (\
            author_account_id, author_name, author_url, blurhash, description, embed_url, \
            height, html, image_content_type, image_description, image_file_name, \
            image_file_size, image_storage_schema_version, image_updated_at, language, \
            link_type, provider_name, provider_url, published_at, title, trendable, type, \
            unverified_author_account_id, url, width, created_at, updated_at\
         ) VALUES (\
            $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,\
            $20,$21,$22,$23,$24,$25,now(),now()\
         ) RETURNING {CARD_COLUMNS}"
        )))
        .bind(card.author_account_id)
        .bind(card.author_name)
        .bind(card.author_url)
        .bind(image.and_then(|image| image.blurhash.clone()))
        .bind(card.description)
        .bind(card.embed_url)
        .bind(card.height)
        .bind(card.html)
        .bind(image.map(|image| image.content_type.clone()))
        .bind(card.image_description)
        .bind(image.map(|image| image.file_name.clone()))
        .bind(image.map(|image| image.file_size))
        .bind(image.and_then(|image| image.storage_schema_version))
        .bind(image.and_then(|image| image.updated_at))
        .bind(card.language)
        .bind(card.link_type.map(LinkType::as_i32))
        .bind(card.provider_name)
        .bind(card.provider_url)
        .bind(card.published_at)
        .bind(card.title)
        .bind(card.trendable)
        .bind(card.card_type.as_i32())
        .bind(card.unverified_author_account_id)
        .bind(card.url)
        .bind(card.width)
        .fetch_one(pool)
        .await?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(trendable: Option<bool>, reviewed_at: Option<i64>) -> Provider {
        Provider {
            trendable,
            reviewed_at,
            requested_review_at: None,
        }
    }

    #[test]
    fn trendable_prefers_the_card_then_the_provider() {
        assert_eq!(trendable(Some(true), None), Some(true));
        assert_eq!(
            trendable(Some(false), Some(&provider(Some(true), None))),
            Some(false)
        );
        assert_eq!(
            trendable(None, Some(&provider(Some(true), None))),
            Some(true)
        );
        assert_eq!(trendable(None, None), None);
        assert_eq!(trendable(None, Some(&provider(None, None))), Some(false));
    }

    #[test]
    fn a_decided_card_never_requires_review() {
        assert!(!requires_review(Some(true), None));
        assert!(!requires_review(Some(false), Some(&provider(None, None))));
        assert!(requires_review(None, None));
        assert!(requires_review(None, Some(&provider(None, None))));
        assert!(!requires_review(None, Some(&provider(None, Some(1)))));
    }

    #[test]
    fn missing_image_collapses_to_the_file_name_once_dimensions_are_known() {
        assert!(missing_image(Some(0), Some(0), None));
        assert!(missing_image(Some(640), Some(360), Some("   ")));
        assert!(!missing_image(Some(640), Some(360), Some("pic.jpg")));
        assert!(!missing_image(None, Some(0), None));
    }

    #[test]
    fn appropriate_only_for_a_complete_article_link() {
        let base = TrendFacts {
            card_type: Type::Link,
            link_type: LinkType::Article,
            title: "T",
            description: "D",
            has_image: true,
            provider_name: "P",
        };
        assert!(appropriate_for_trends(&base));
        assert!(!appropriate_for_trends(&TrendFacts {
            has_image: false,
            ..base
        }));
        assert!(!appropriate_for_trends(&TrendFacts {
            title: "  ",
            ..base
        }));
        assert!(!appropriate_for_trends(&TrendFacts {
            card_type: Type::Photo,
            ..base
        }));
    }
}
