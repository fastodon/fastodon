use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use indexmap::IndexMap;
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::config::cache;
use crate::error::{AppError, AppResult};
use crate::support::paperclip::attachment::{Attachment, Id, Options, Style, UrlOverrides};

pub const FAVICON_SIZES: [u32; 3] = [16, 32, 48];

pub const APPLE_ICON_SIZES: [u32; 11] = [57, 60, 72, 76, 114, 120, 144, 152, 167, 180, 1024];

pub const ANDROID_ICON_SIZES: [u32; 9] = [36, 48, 72, 96, 144, 192, 256, 384, 512];

pub fn app_icon_sizes() -> Vec<u32> {
    let mut sizes: Vec<u32> = Vec::new();
    for size in APPLE_ICON_SIZES.iter().chain(ANDROID_ICON_SIZES.iter()) {
        if !sizes.contains(size) {
            sizes.push(*size);
        }
    }
    sizes
}

fn square_styles(sizes: &[u32]) -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    for size in sizes {
        styles.insert(
            size.to_string(),
            Style {
                format: Some("png".to_owned()),
                geometry: Some(format!("{size}x{size}#")),
                ..Style::default()
            },
        );
    }
    styles
}

fn thumbnail_styles() -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    styles.insert(
        "@1x".to_owned(),
        Style {
            format: Some("png".to_owned()),
            geometry: Some("1200x630#".to_owned()),
            blurhash: true,
            ..Style::default()
        },
    );
    styles.insert(
        "@2x".to_owned(),
        Style {
            format: Some("png".to_owned()),
            geometry: Some("2400x1260#".to_owned()),
            ..Style::default()
        },
    );
    styles
}

pub fn styles(var: &str) -> IndexMap<String, Style> {
    match var {
        "app_icon" => square_styles(&app_icon_sizes()),
        "favicon" => square_styles(&FAVICON_SIZES),
        "thumbnail" => thumbnail_styles(),
        _ => IndexMap::new(),
    }
}

pub const COLUMNS: &str = "id, blurhash, created_at, file_content_type, file_file_name, \
     file_file_size, file_updated_at, meta, updated_at, var";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct SiteUpload {
    pub id: i64,
    pub blurhash: Option<String>,
    pub created_at: NaiveDateTime,
    pub file_content_type: Option<String>,
    pub file_file_name: Option<String>,
    pub file_file_size: Option<i32>,
    pub file_updated_at: Option<NaiveDateTime>,
    pub meta: Option<Value>,
    pub updated_at: NaiveDateTime,
    pub var: String,
}

pub fn cache_key(var: &str) -> String {
    format!("site_uploads/{var}")
}

fn is_image_content_type(content_type: &str) -> bool {
    content_type.starts_with("image/") && !content_type.contains('\n')
}

pub const MODEL_NAME: &str = "site_upload";

pub fn validation_entries(
    file_file_name: Option<&str>,
    file_content_type: Option<&str>,
    var: Option<&str>,
    var_taken: bool,
) -> Vec<crate::app::lib::validation_error_formatter::Entry> {
    use crate::app::lib::validation_error_formatter::Entry;

    let mut errors = Vec::new();

    if file_content_type.is_some_and(|content_type| !is_image_content_type(content_type)) {
        errors.extend(crate::models::media_attachment::content_type_entries(
            MODEL_NAME, "file",
        ));
    }

    if file_file_name.is_none_or(is_blank) {
        errors.push(Entry::new(MODEL_NAME, "file", "blank"));
    }

    if var.is_none_or(is_blank) {
        errors.push(Entry::new(MODEL_NAME, "var", "blank"));
    }
    if var_taken {
        errors.push(Entry::new(MODEL_NAME, "var", "taken"));
    }

    errors
}

pub fn validation_messages(
    locale: &str,
    file_file_name: Option<&str>,
    file_content_type: Option<&str>,
    var: Option<&str>,
    var_taken: bool,
) -> Vec<String> {
    validation_entries(file_file_name, file_content_type, var, var_taken)
        .iter()
        .map(|entry| entry.full_message(locale))
        .collect()
}

pub fn meta_for(bytes: &[u8]) -> Value {
    match crate::vendor::fast_image::size(bytes) {
        Some((width, height)) => json!({ "width": width, "height": height }),
        None => json!({ "width": Value::Null, "height": Value::Null }),
    }
}

impl SiteUpload {
    pub async fn find_by_var(pool: &PgPool, var: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM site_uploads WHERE var = $1"
        )))
        .bind(var)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn cached_by_var(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        var: &str,
    ) -> AppResult<Option<Self>> {
        let key = cache_key(var);
        if let Some(hit) = cache::read(redis, &key).await? {
            return Ok(match hit {
                Value::Null => None,
                value => Some(serde_json::from_value(value).map_err(AppError::from)?),
            });
        }
        let found = Self::find_by_var(pool, var).await?;
        cache::write(redis, &key, &Self::to_cache_value(found.as_ref())?).await?;
        Ok(found)
    }

    fn to_cache_value(found: Option<&Self>) -> AppResult<Value> {
        match found {
            None => Ok(Value::Null),
            Some(row) => serde_json::to_value(row).map_err(AppError::from),
        }
    }

    pub fn cache_key(&self) -> String {
        cache_key(&self.var)
    }

    pub async fn clear_cache(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        cache::delete(redis, &self.cache_key()).await
    }

    pub fn width(&self) -> Option<i64> {
        self.meta.as_ref()?.get("width")?.as_i64()
    }

    pub fn height(&self) -> Option<i64> {
        self.meta.as_ref()?.get("height")?.as_i64()
    }

    pub fn file_attachment(&self) -> Attachment {
        Attachment {
            class_name: "SiteUpload".to_owned(),
            name: "file".to_owned(),
            id: Id::Integer(self.id),
            to_param: Some(self.id.to_string()),
            local: None,
            storage_schema_version: 0,
            original_filename: self.file_file_name.clone(),
            content_type: self.file_content_type.clone(),
            updated_at: self
                .file_updated_at
                .map(|stamp| stamp.and_utc().timestamp()),
            fingerprint: None,
            styles: styles(&self.var),
            default_style: "original".to_owned(),
        }
    }

    pub async fn upsert(
        pool: &PgPool,
        var: &str,
        file_file_name: &str,
        file_content_type: &str,
        file_file_size: i32,
        meta: &Value,
        blurhash: Option<&str>,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO site_uploads \
             (var, file_file_name, file_content_type, file_file_size, file_updated_at, meta, \
              blurhash, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,now(),$5,$6,now(),now()) \
             ON CONFLICT (var) DO UPDATE SET file_file_name = EXCLUDED.file_file_name, \
             file_content_type = EXCLUDED.file_content_type, \
             file_file_size = EXCLUDED.file_file_size, \
             file_updated_at = EXCLUDED.file_updated_at, meta = EXCLUDED.meta, \
             blurhash = EXCLUDED.blurhash, updated_at = now() \
             RETURNING {COLUMNS}"
        )))
        .bind(var)
        .bind(file_file_name)
        .bind(file_content_type)
        .bind(file_file_size)
        .bind(meta)
        .bind(blurhash)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM site_uploads WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.clear_cache(redis).await
    }

    pub fn file_url(&self, options: &Options, style: Option<&str>) -> String {
        let attachment = self.file_attachment();
        attachment
            .url(options, style, UrlOverrides::NONE)
            .or_else(|_| attachment.default_url(options, style))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_icon_sizes_are_the_apple_sizes_then_the_new_android_ones() {
        assert_eq!(
            app_icon_sizes(),
            vec![
                57, 60, 72, 76, 114, 120, 144, 152, 167, 180, 1024, 36, 48, 96, 192, 256, 384, 512
            ]
        );
    }

    #[test]
    fn every_var_gets_the_styles_upstream_declares() {
        let icons = styles("app_icon");
        assert_eq!(icons.len(), 18);
        assert_eq!(icons["57"].geometry.as_deref(), Some("57x57#"));
        assert_eq!(icons["512"].format.as_deref(), Some("png"));

        let favicons = styles("favicon");
        assert_eq!(favicons.keys().collect::<Vec<_>>(), vec!["16", "32", "48"]);

        let thumbnails = styles("thumbnail");
        assert_eq!(thumbnails.keys().collect::<Vec<_>>(), vec!["@1x", "@2x"]);
        assert!(thumbnails["@1x"].blurhash);
        assert!(!thumbnails["@2x"].blurhash);
        assert_eq!(thumbnails["@2x"].geometry.as_deref(), Some("2400x1260#"));

        assert!(styles("mascot").is_empty());
        assert!(styles("nonesuch").is_empty());
    }

    #[test]
    fn the_cache_key_is_namespaced_by_var() {
        assert_eq!(cache_key("thumbnail"), "site_uploads/thumbnail");
    }

    #[test]
    fn the_messages_are_the_ones_rails_reports() {
        assert!(validation_messages(
            "en",
            Some("a.png"),
            Some("image/png"),
            Some("thumbnail"),
            false
        )
        .is_empty());
        assert_eq!(
            validation_messages("en", None, Some("text/plain"), Some(""), true),
            vec![
                "File content type is invalid",
                "File is invalid",
                "File can't be blank",
                "Var can't be blank",
                "Var has already been taken",
            ]
        );
        assert!(validation_messages("en", Some("a.png"), None, Some("mascot"), false).is_empty());
    }
}
