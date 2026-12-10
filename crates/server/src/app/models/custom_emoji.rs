use crate::vendor::ruby_string::is_blank;
use std::collections::HashSet;

use chrono::NaiveDateTime;
use indexmap::IndexMap;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::support::paperclip::attachment::{Attachment, Id, Style};
use crate::support::paperclip::write;

pub const LIMIT: i32 = 256 * 1024;
pub const MINIMUM_SHORTCODE_SIZE: usize = 2;
pub const MAX_SHORTCODE_SIZE: usize = 128;
pub const MAX_FEDERATED_SHORTCODE_SIZE: usize = 2048;

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error(transparent)]
    Application(#[from] AppError),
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
pub const IMAGE_MIME_TYPES: [&str; 3] = ["image/png", "image/gif", "image/webp"];

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct CustomEmojiRow {
    pub id: i64,
    pub category_id: Option<i64>,
    pub created_at: NaiveDateTime,
    pub disabled: bool,
    pub domain: Option<String>,
    pub image_content_type: Option<String>,
    pub image_file_name: Option<String>,
    pub image_file_size: Option<i32>,
    pub image_remote_url: Option<String>,
    pub image_storage_schema_version: Option<i32>,
    pub image_updated_at: Option<NaiveDateTime>,
    pub shortcode: String,
    pub updated_at: NaiveDateTime,
    pub uri: Option<String>,
    pub visible_in_picker: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ImageUpload<'a> {
    pub path: &'a std::path::Path,
    pub original_file_name: &'a str,
    pub claimed_content_type: &'a str,
}

#[derive(Debug, Clone)]
pub struct NewCustomEmoji {
    pub shortcode: String,
    pub domain: Option<String>,
    pub category_id: Option<i64>,
    pub disabled: bool,
    pub visible_in_picker: bool,
    pub image_content_type: Option<String>,
    pub image_file_name: Option<String>,
    pub image_file_size: Option<i32>,
    pub image_remote_url: Option<String>,
    pub image_storage_schema_version: Option<i32>,
    pub image_updated_at: Option<NaiveDateTime>,
    pub uri: Option<String>,
}

pub(crate) const COLUMNS: &str = "id, category_id, created_at, disabled, domain, \
    image_content_type, image_file_name, image_file_size, image_remote_url, \
    image_storage_schema_version, image_updated_at, shortcode, updated_at, uri, \
    visible_in_picker";

pub fn is_local(domain: Option<&str>) -> bool {
    domain.is_none()
}

pub fn normalize_domain(domain: &str) -> String {
    crate::vendor::ruby_string::strip(&crate::vendor::ruby_string::downcase(domain)).to_owned()
}

fn is_shortcode_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn is_boundary_forbidden(character: char) -> bool {
    crate::vendor::posix::is_alnum(character) || character == ':'
}

pub fn scan_shortcodes(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut result: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut i = 0;

    while i < n {
        if chars[i] == ':' {
            let lookbehind_ok = i == 0 || !is_boundary_forbidden(chars[i - 1]);
            if lookbehind_ok {
                let body_start = i + 1;
                let mut j = body_start;
                while j < n && is_shortcode_char(chars[j]) {
                    j += 1;
                }
                let body_len = j - body_start;
                if body_len >= MINIMUM_SHORTCODE_SIZE && j < n && chars[j] == ':' {
                    let lookahead_ok = j + 1 == n || !is_boundary_forbidden(chars[j + 1]);
                    if lookahead_ok {
                        let shortcode: String = chars[body_start..j].iter().collect();
                        if seen.insert(shortcode.clone()) {
                            result.push(shortcode);
                        }
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }

    result
}

pub fn shortcode_format_valid(shortcode: &str) -> bool {
    let mut count = 0usize;
    for character in shortcode.chars() {
        if !is_shortcode_char(character) {
            return false;
        }
        count += 1;
    }
    count >= 2
}

pub fn shortcode_length_valid(shortcode: &str, local: bool) -> bool {
    let length = shortcode.chars().count();
    let maximum = if local {
        MAX_SHORTCODE_SIZE
    } else {
        MAX_FEDERATED_SHORTCODE_SIZE
    };
    length >= MINIMUM_SHORTCODE_SIZE && length <= maximum
}

pub fn shortcode_valid(shortcode: &str, local: bool) -> bool {
    shortcode_format_valid(shortcode) && shortcode_length_valid(shortcode, local)
}

fn cache_key(shortcode: &str, domain: Option<&str>) -> String {
    crate::app::lib::entity_cache::to_key("emoji", &[Some(shortcode), domain])
}

pub const MODEL_NAME: &str = "custom_emoji";

use crate::app::lib::validation_error_formatter::Entry;

impl NewCustomEmoji {
    fn normalize(mut self) -> Self {
        self.domain = self.domain.map(|domain| normalize_domain(&domain));
        self
    }

    pub fn validation_entries(&self, shortcode_taken: bool) -> Vec<Entry> {
        let mut errors = Vec::new();

        if self.image_file_name.as_deref().is_none_or(is_blank) {
            errors.push(Entry::new(MODEL_NAME, "image", "blank"));
        }

        if self.image_file_size.is_some_and(|size| size >= LIMIT) {
            errors.extend(crate::models::media_attachment::file_size_entries(
                MODEL_NAME,
                "image",
                i64::from(LIMIT),
            ));
        }

        if self
            .image_content_type
            .as_deref()
            .is_some_and(|content_type| !IMAGE_MIME_TYPES.contains(&content_type))
        {
            errors.extend(crate::models::media_attachment::content_type_entries(
                MODEL_NAME, "image",
            ));
        }

        if shortcode_taken {
            errors.push(Entry::new(MODEL_NAME, "shortcode", "taken"));
        }

        if !shortcode_format_valid(&self.shortcode) {
            errors.push(Entry::new(MODEL_NAME, "shortcode", "invalid"));
        }

        let length = self.shortcode.chars().count();
        if length < MINIMUM_SHORTCODE_SIZE {
            errors.push(
                Entry::new(MODEL_NAME, "shortcode", "too_short")
                    .counting(MINIMUM_SHORTCODE_SIZE as i64),
            );
        }
        if length > MAX_FEDERATED_SHORTCODE_SIZE {
            errors.push(
                Entry::new(MODEL_NAME, "shortcode", "too_long")
                    .counting(MAX_FEDERATED_SHORTCODE_SIZE as i64),
            );
        }
        if self.domain.is_none() && length > MAX_SHORTCODE_SIZE {
            errors.push(
                Entry::new(MODEL_NAME, "shortcode", "too_long").counting(MAX_SHORTCODE_SIZE as i64),
            );
        }

        errors
    }

    pub fn validation_messages(&self, locale: &str, shortcode_taken: bool) -> Vec<String> {
        self.validation_entries(shortcode_taken)
            .iter()
            .map(|entry| entry.full_message(locale))
            .collect()
    }

    pub async fn errors_for(&self, pool: &PgPool) -> AppResult<Vec<String>> {
        let normalized = self.clone().normalize();
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM custom_emojis \
             WHERE shortcode = $1 AND domain IS NOT DISTINCT FROM $2)",
        )
        .bind(&normalized.shortcode)
        .bind(&normalized.domain)
        .fetch_one(pool)
        .await?;
        Ok(normalized.validation_messages(
            &crate::app::lib::validation_error_formatter::current_locale(),
            exists,
        ))
    }

    fn validate(&self, shortcode_taken: bool) -> AppResult<()> {
        let errors = self.validation_entries(shortcode_taken);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ))
        }
    }
}

pub fn image_styles() -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    styles.insert(
        "static".to_owned(),
        Style {
            format: Some("png".to_owned()),
            static_image: true,
            ..Style::default()
        },
    );
    styles
}

impl CustomEmojiRow {
    pub fn image_attachment(&self) -> Attachment {
        Attachment {
            class_name: "CustomEmoji".to_owned(),
            name: "image".to_owned(),
            id: Id::Integer(self.id),
            to_param: Some(self.id.to_string()),
            local: Some(self.is_local()),
            storage_schema_version: self.image_storage_schema_version.unwrap_or(0),
            original_filename: self.image_file_name.clone(),
            content_type: self.image_content_type.clone(),
            updated_at: self
                .image_updated_at
                .map(|stamp| stamp.and_utc().timestamp()),
            fingerprint: None,
            styles: image_styles(),
            default_style: "original".to_owned(),
        }
    }

    pub fn is_local(&self) -> bool {
        self.domain.is_none()
    }

    pub fn object_type(&self) -> &'static str {
        "emoji"
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.shortcode
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emojis WHERE id = $1"
        )))
        .bind(id)
        .fetch_one(pool)
        .await?)
    }

    async fn query_scope(pool: &PgPool, tail: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emojis {tail}"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn local(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::query_scope(pool, "WHERE domain IS NULL").await
    }

    pub async fn remote(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::query_scope(pool, "WHERE domain IS NOT NULL").await
    }

    pub async fn enabled(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::query_scope(pool, "WHERE disabled = FALSE").await
    }

    pub async fn alphabetic(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::query_scope(pool, "ORDER BY domain ASC, shortcode ASC").await
    }

    pub async fn listed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::query_scope(
            pool,
            "WHERE domain IS NULL AND disabled = FALSE AND visible_in_picker = TRUE",
        )
        .await
    }

    pub async fn by_domain_and_subdomains(pool: &PgPool, domain: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emojis \
             WHERE domain = $1 OR domain ILIKE $2"
        )))
        .bind(domain)
        .bind(format!(
            "%.{}",
            crate::models::application_record::sanitize_sql_like(domain)
        ))
        .fetch_all(pool)
        .await?)
    }

    pub async fn search(pool: &PgPool, shortcode: &str) -> AppResult<Vec<Self>> {
        let escaped = crate::models::application_record::sanitize_sql_like(shortcode);
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emojis \
             WHERE shortcode ILIKE $1"
        )))
        .bind(format!("%{escaped}%"))
        .fetch_all(pool)
        .await?)
    }

    pub async fn from_text(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        text: &str,
        domain: Option<&str>,
    ) -> AppResult<Vec<Self>> {
        let shortcodes = scan_shortcodes(text);
        if shortcodes.is_empty() {
            return Ok(Vec::new());
        }
        crate::app::lib::entity_cache::emoji(pool, redis, &shortcodes, domain).await
    }

    pub async fn local_counterpart(&self, pool: &PgPool) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emojis \
             WHERE shortcode = $1 AND domain IS NULL LIMIT 1"
        )))
        .bind(&self.shortcode)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn featured(&self, pool: &PgPool) -> AppResult<bool> {
        let Some(category_id) = self.category_id else {
            return Ok(false);
        };
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM custom_emoji_categories \
             WHERE id = $1 AND featured_emoji_id = $2)",
        )
        .bind(category_id)
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        new: NewCustomEmoji,
    ) -> AppResult<Self> {
        let new = new.normalize();
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM custom_emojis \
             WHERE shortcode = $1 AND domain IS NOT DISTINCT FROM $2)",
        )
        .bind(&new.shortcode)
        .bind(&new.domain)
        .fetch_one(pool)
        .await?;
        new.validate(exists)?;
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO custom_emojis \
             (shortcode, domain, category_id, disabled, visible_in_picker, \
              image_content_type, image_file_name, image_file_size, image_remote_url, \
              image_storage_schema_version, image_updated_at, uri, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,now(),now()) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.shortcode)
        .bind(new.domain)
        .bind(new.category_id)
        .bind(new.disabled)
        .bind(new.visible_in_picker)
        .bind(new.image_content_type)
        .bind(new.image_file_name)
        .bind(new.image_file_size)
        .bind(new.image_remote_url)
        .bind(new.image_storage_schema_version)
        .bind(new.image_updated_at)
        .bind(new.uri)
        .fetch_one(pool)
        .await?;
        row.remove_entity_cache(redis).await?;
        Ok(row)
    }

    pub async fn create_from_upload(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        new: NewCustomEmoji,
        upload: &ImageUpload<'_>,
        storage: &Storage<'_>,
    ) -> Result<Self, UploadError> {
        let mut new = new;
        let source = upload.path;
        let prepared = crate::models::concerns::attachmentable::prepare_attachment_detached(
            source,
            upload.original_file_name,
            upload.claimed_content_type,
            false,
        )
        .await?;
        new.image_file_name = Some(prepared.file_name);
        new.image_content_type = Some(prepared.content_type);
        new.image_file_size = Some(prepared.file_size);
        new.image_updated_at = Some(chrono::Utc::now().naive_utc());
        let row = Self::create(pool, redis, new).await?;
        let attachment = row.image_attachment();
        let processed = match write::process_detached(&attachment, source).await {
            Ok(processed) => processed,
            Err(error) => {
                let _ = sqlx::query("DELETE FROM custom_emojis WHERE id=$1")
                    .bind(row.id)
                    .execute(pool)
                    .await;
                return Err(error.into());
            }
        };
        if let Err(error) =
            write::save(&attachment, storage.options, &processed, storage.store).await
        {
            let _ = write::destroy(&attachment, storage.options, storage.store).await;
            let _ = sqlx::query("DELETE FROM custom_emojis WHERE id=$1")
                .bind(row.id)
                .execute(pool)
                .await;
            return Err(error.into());
        }
        Ok(row)
    }

    pub async fn find_by_shortcode_and_domain(
        pool: &PgPool,
        shortcode: &str,
        domain: Option<&str>,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emojis \
             WHERE shortcode = $1 AND domain IS NOT DISTINCT FROM $2"
        )))
        .bind(shortcode)
        .bind(domain)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_local_case_insensitive(
        pool: &PgPool,
        shortcode: &str,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM custom_emojis \
             WHERE domain IS NULL AND LOWER(shortcode) = LOWER($1) LIMIT 1"
        )))
        .bind(shortcode)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn replace_from_upload(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        upload: &ImageUpload<'_>,
        category_id: Option<i64>,
        visible_in_picker: bool,
        storage: &Storage<'_>,
    ) -> Result<Self, UploadError> {
        let prepared = crate::models::concerns::attachmentable::prepare_attachment_detached(
            upload.path,
            upload.original_file_name,
            upload.claimed_content_type,
            false,
        )
        .await?;
        let new = NewCustomEmoji {
            shortcode: self.shortcode.clone(),
            domain: None,
            category_id,
            disabled: self.disabled,
            visible_in_picker,
            image_content_type: Some(prepared.content_type),
            image_file_name: Some(prepared.file_name),
            image_file_size: Some(prepared.file_size),
            image_remote_url: None,
            image_storage_schema_version: self.image_storage_schema_version,
            image_updated_at: Some(chrono::Utc::now().naive_utc()),
            uri: self.uri.clone(),
        };
        self.replace_image(pool, redis, storage, upload.path, new)
            .await
    }

    pub async fn process_remote_tag(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        storage: &Storage<'_>,
        fetch: crate::models::concerns::remotable::Fetch<'_>,
        domain: Option<&str>,
        tag: &serde_json::Value,
    ) -> AppResult<()> {
        use crate::app::lib::activitypub::parser::custom_emoji_parser as parser;

        let Some(shortcode) = parser::shortcode(tag).filter(|value| !value.is_empty()) else {
            return Ok(());
        };
        let image_remote_url = match parser::image_remote_url(tag) {
            Some(serde_json::Value::String(url)) if !url.is_empty() => url.clone(),
            _ => return Ok(()),
        };
        let uri = match parser::uri(tag) {
            Some(serde_json::Value::String(uri)) => Some(uri.clone()),
            _ => None,
        };
        let updated_at = parser::updated_at(tag);

        let existing = Self::find_by_shortcode_and_domain(pool, &shortcode, domain).await?;
        if let Some(emoji) = &existing {
            let unchanged = emoji.image_remote_url.as_deref() == Some(image_remote_url.as_str());
            let not_newer = updated_at.is_none_or(|updated| updated < emoji.updated_at);
            if unchanged && not_newer {
                return Ok(());
            }
        }

        match existing {
            Some(emoji) => {
                let _ = emoji
                    .download_image(pool, redis, Some(&image_remote_url), storage, fetch)
                    .await;
            }
            None => {
                let outcome = crate::models::concerns::remotable::download(
                    Some(&image_remote_url),
                    LIMIT as usize,
                    true,
                    fetch,
                )
                .await;
                let crate::models::concerns::remotable::Outcome::Downloaded(staged) = outcome
                else {
                    return Ok(());
                };
                let Ok(staging) = tempfile::tempdir() else {
                    return Ok(());
                };
                let path = staging.path().join(&staged.original_filename);
                if tokio::fs::write(&path, &staged.bytes).await.is_err() {
                    return Ok(());
                }
                let detected =
                    crate::support::paperclip::content_type_detector::detect_detached(&path).await;
                let new = NewCustomEmoji {
                    shortcode,
                    domain: domain.map(str::to_owned),
                    category_id: None,
                    disabled: false,
                    visible_in_picker: true,
                    image_content_type: None,
                    image_file_name: None,
                    image_file_size: None,
                    image_remote_url: Some(image_remote_url),
                    image_storage_schema_version: Some(1),
                    image_updated_at: None,
                    uri,
                };
                let _ = Self::create_from_upload(
                    pool,
                    redis,
                    new,
                    &ImageUpload {
                        path: &path,
                        original_file_name: &staged.original_filename,
                        claimed_content_type: &detected,
                    },
                    storage,
                )
                .await;
            }
        }

        Ok(())
    }

    pub async fn copy(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        storage: &Storage<'_>,
    ) -> Result<Self, UploadError> {
        let Some(source_key) = self
            .image_attachment()
            .path(storage.options, None)
            .map_err(write::Error::Attachment)?
        else {
            return Ok(self.adopt_without_image(pool, redis).await?);
        };

        let staging = tempfile::tempdir().map_err(write::Error::Io)?;
        let local = staging.path().join("source");
        if !storage
            .store
            .copy_to_local_file(&source_key, &local)
            .await
            .map_err(write::Error::Storage)?
        {
            return Err(UploadError::Paperclip(write::Error::Processor(format!(
                "the storage backend has no object at {source_key}"
            ))));
        }

        let restaged = tempfile::tempdir().map_err(write::Error::Io)?;
        let staged = crate::support::paperclip::io_adapters::stage_to_file(
            &crate::support::paperclip::io_adapters::Assigned::Attachment {
                path: &local,
                original_filename: self.image_file_name.as_deref().unwrap_or_default(),
                content_type: self.image_content_type.as_deref().unwrap_or_default(),
            },
            restaged.path(),
        )
        .await
        .map_err(|error| write::Error::Processor(error.to_string()))?;

        let new = NewCustomEmoji {
            shortcode: self.shortcode.clone(),
            domain: None,
            category_id: None,
            disabled: false,
            visible_in_picker: true,
            image_content_type: Some(staged.content_type.clone()),
            image_file_name: Some(staged.original_filename.clone()),
            image_file_size: Some(i32::try_from(staged.size).unwrap_or(i32::MAX)),
            image_remote_url: None,
            image_storage_schema_version: self.image_storage_schema_version,
            image_updated_at: Some(chrono::Utc::now().naive_utc()),
            uri: None,
        };

        match self.local_counterpart(pool).await? {
            Some(existing) => {
                existing
                    .replace_image(pool, redis, storage, &staged.path, new)
                    .await
            }
            None => {
                Self::create_from_upload(
                    pool,
                    redis,
                    new,
                    &ImageUpload {
                        path: &staged.path,
                        original_file_name: &staged.original_filename,
                        claimed_content_type: &staged.content_type,
                    },
                    storage,
                )
                .await
            }
        }
    }

    async fn adopt_without_image(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Self> {
        if let Some(existing) = self.local_counterpart(pool).await? {
            return Ok(existing);
        }
        Self::create(
            pool,
            redis,
            NewCustomEmoji {
                shortcode: self.shortcode.clone(),
                domain: None,
                category_id: None,
                disabled: false,
                visible_in_picker: true,
                image_content_type: None,
                image_file_name: None,
                image_file_size: None,
                image_remote_url: None,
                image_storage_schema_version: self.image_storage_schema_version,
                image_updated_at: None,
                uri: None,
            },
        )
        .await
    }

    async fn replace_image(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        storage: &Storage<'_>,
        source: &std::path::Path,
        new: NewCustomEmoji,
    ) -> Result<Self, UploadError> {
        let old_attachment = self.image_attachment();
        let mut candidate = self.clone();
        candidate.image_content_type = new.image_content_type.clone();
        candidate.image_file_name = new.image_file_name.clone();
        candidate.image_file_size = new.image_file_size;
        candidate.image_remote_url = new.image_remote_url.clone();
        candidate.image_storage_schema_version = new.image_storage_schema_version;
        candidate.image_updated_at = new.image_updated_at;
        candidate.category_id = new.category_id;
        candidate.visible_in_picker = new.visible_in_picker;
        let attachment = candidate.image_attachment();
        let processed = write::process_detached(&attachment, source).await?;
        if let Err(error) =
            write::save(&attachment, storage.options, &processed, storage.store).await
        {
            let _ = write::destroy(&attachment, storage.options, storage.store).await;
            return Err(error.into());
        }
        let updated = match sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE custom_emojis SET image_content_type=$2, image_file_name=$3, \
             image_file_size=$4, image_remote_url=$5, image_storage_schema_version=$6, \
             image_updated_at=$7, category_id=$8, visible_in_picker=$9, updated_at=now() \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(&new.image_content_type)
        .bind(&new.image_file_name)
        .bind(new.image_file_size)
        .bind(&new.image_remote_url)
        .bind(new.image_storage_schema_version)
        .bind(new.image_updated_at)
        .bind(new.category_id)
        .bind(new.visible_in_picker)
        .fetch_one(pool)
        .await
        {
            Ok(updated) => updated,
            Err(error) => {
                let _ = write::destroy(&attachment, storage.options, storage.store).await;
                return Err(UploadError::Application(error.into()));
            }
        };
        let _ = write::destroy(&old_attachment, storage.options, storage.store).await;
        updated
            .remove_entity_cache(redis)
            .await
            .map_err(UploadError::Application)?;
        Ok(updated)
    }

    pub async fn download_image(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        url: Option<&str>,
        storage: &Storage<'_>,
        fetch: crate::models::concerns::remotable::Fetch<'_>,
    ) -> Result<Self, UploadError> {
        use crate::models::concerns::remotable;

        let url = url.or(self.image_remote_url.as_deref());
        let outcome = remotable::download(url, LIMIT as usize, true, fetch).await;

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
                let prepared =
                    crate::models::concerns::attachmentable::prepare_attachment_detached(
                        &path,
                        &staged.original_filename,
                        &detected,
                        false,
                    )
                    .await?;
                let new = NewCustomEmoji {
                    shortcode: self.shortcode.clone(),
                    domain: self.domain.clone(),
                    category_id: self.category_id,
                    disabled: self.disabled,
                    visible_in_picker: self.visible_in_picker,
                    image_content_type: Some(prepared.content_type),
                    image_file_name: Some(prepared.file_name),
                    image_file_size: Some(prepared.file_size),
                    image_remote_url: url.map(str::to_owned),
                    image_storage_schema_version: self.image_storage_schema_version,
                    image_updated_at: Some(chrono::Utc::now().naive_utc()),
                    uri: self.uri.clone(),
                };
                match self.replace_image(pool, redis, storage, &path, new).await {
                    Ok(row) => Ok(row),
                    Err(UploadError::Paperclip(_)) => {
                        let _ = write::destroy(
                            &self.image_attachment(),
                            storage.options,
                            storage.store,
                        )
                        .await;
                        Ok(self.clear_image(pool, redis).await?)
                    }
                    Err(error) => Err(error),
                }
            }
            remotable::Outcome::Rescued(_) | remotable::Outcome::Raised(_)
                if self
                    .image_file_name
                    .as_deref()
                    .is_some_and(|name| !is_blank(name)) =>
            {
                let _ =
                    write::destroy(&self.image_attachment(), storage.options, storage.store).await;
                Ok(self.clear_image(pool, redis).await?)
            }
            remotable::Outcome::Rescued(_) | remotable::Outcome::Raised(_) => Ok(self.clone()),
        }
    }

    async fn clear_image(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<Self> {
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE custom_emojis SET image_content_type=NULL, image_file_name=NULL, \
             image_file_size=NULL, image_updated_at=NULL, updated_at=now() \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        row.remove_entity_cache(redis).await?;
        Ok(row)
    }

    pub async fn destroy(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        storage: &Storage<'_>,
    ) -> Result<(), UploadError> {
        sqlx::query("DELETE FROM custom_emojis WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await
            .map_err(|error| UploadError::Application(error.into()))?;
        write::destroy(&self.image_attachment(), storage.options, storage.store).await?;
        self.remove_entity_cache(redis)
            .await
            .map_err(UploadError::Application)?;
        Ok(())
    }

    pub async fn remove_entity_cache(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        crate::config::cache::delete(redis, &cache_key(&self.shortcode, self.domain.as_deref()))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_simple_shortcodes_in_order_uniqued() {
        assert_eq!(
            scan_shortcodes("hi :blobcat: and :blobcat: :thumbsup:"),
            ["blobcat", "thumbsup"]
        );
    }

    #[test]
    fn adjacent_colons_break_the_boundary() {
        assert!(scan_shortcodes(":foo::bar:").is_empty());
    }

    #[test]
    fn alnum_boundary_rejects_flanking_letters() {
        assert!(scan_shortcodes("a:blob:").is_empty());
        assert!(scan_shortcodes(":blob:z").is_empty());
        assert_eq!(scan_shortcodes("(:blob:)"), ["blob"]);
    }

    #[test]
    fn unicode_alnum_is_a_forbidden_boundary() {
        assert!(scan_shortcodes("é:blob:").is_empty());
    }

    #[test]
    fn one_char_body_is_too_short() {
        assert!(scan_shortcodes(":a:").is_empty());
        assert_eq!(scan_shortcodes(":ab:"), ["ab"]);
    }

    #[test]
    fn format_and_length_rules() {
        assert!(shortcode_format_valid("blob_cat2"));
        assert!(!shortcode_format_valid("a"));
        assert!(!shortcode_format_valid("bad-dash"));
        assert!(!shortcode_format_valid("acÉ"));

        let long = "a".repeat(200);
        assert!(shortcode_length_valid(&long, false));
        assert!(!shortcode_length_valid(&long, true));
        assert!(shortcode_valid(&long, false));
        assert!(!shortcode_valid(&long, true));
    }

    #[test]
    fn domain_normalize_and_local() {
        assert_eq!(normalize_domain("  Example.COM \t"), "example.com");
        assert!(is_local(None));
        assert!(!is_local(Some("example.com")));
    }
}
