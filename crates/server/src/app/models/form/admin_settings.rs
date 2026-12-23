use crate::vendor::ruby_string::is_blank;
use indexmap::IndexMap;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::activitypub_context::Settings as SettingsReader;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::UploadedFile;
use crate::vendor::psych::Value as YamlValue;

pub const OBJECT_PARAM: &str = "form_admin_settings";

pub const KEYS: [&str; 47] = [
    "site_contact_username",
    "site_contact_email",
    "site_title",
    "site_short_description",
    "site_extended_description",
    "site_terms",
    "registrations_mode",
    "closed_registrations_message",
    "bootstrap_timeline_accounts",
    "theme",
    "activity_api_enabled",
    "peers_api_enabled",
    "preview_sensitive_media",
    "custom_css",
    "profile_directory",
    "thumbnail",
    "thumbnail_description",
    "mascot",
    "trends",
    "trendable_by_default",
    "show_domain_blocks",
    "show_domain_blocks_rationale",
    "allow_referrer_origin",
    "noindex",
    "require_invite_text",
    "media_cache_retention_period",
    "content_cache_retention_period",
    "backups_retention_period",
    "status_page_url",
    "captcha_enabled",
    "authorized_fetch",
    "app_icon",
    "favicon",
    "min_age",
    "local_live_feed_access",
    "remote_live_feed_access",
    "local_topic_feed_access",
    "remote_topic_feed_access",
    "landing_page",
    "wrapstodon",
    "email_footer_text",
    "opt_in_server_directory",
    "opt_in_server_recommendation",
    "postpone_confirmation_emails",
    "theme_color",
    "custom_robots",
    "override_robots",
];

pub const INTEGER_KEYS: [&str; 4] = [
    "media_cache_retention_period",
    "content_cache_retention_period",
    "backups_retention_period",
    "min_age",
];

pub const BOOLEAN_KEYS: [&str; 16] = [
    "allow_referrer_origin",
    "timeline_preview",
    "activity_api_enabled",
    "peers_api_enabled",
    "preview_sensitive_media",
    "profile_directory",
    "trends",
    "trendable_by_default",
    "noindex",
    "require_invite_text",
    "captcha_enabled",
    "opt_in_server_directory",
    "opt_in_server_recommendation",
    "wrapstodon",
    "postpone_confirmation_emails",
    "override_robots",
];

pub const UPLOAD_KEYS: [&str; 4] = ["thumbnail", "mascot", "app_icon", "favicon"];

pub const DIGEST_KEYS: [&str; 1] = ["custom_css"];

pub const UPLOAD_MIME_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

pub const DESCRIPTION_LIMIT: usize = 200;

pub const DOMAIN_BLOCK_AUDIENCES: [&str; 3] = ["disabled", "users", "all"];

pub const REGISTRATION_MODES: [&str; 3] = ["open", "approved", "none"];

pub const FEED_ACCESS_MODES: [&str; 3] = ["public", "authenticated", "disabled"];

pub const ALTERNATE_FEED_ACCESS_MODES: [&str; 2] = ["public", "authenticated"];

pub const LANDING_PAGE: [&str; 4] = ["trends", "overview", "local_feed", "about"];

/// `AUTHORIZED_FETCH_MODES`.
pub const AUTHORIZED_FETCH_MODES: [crate::app::helpers::authorized_fetch_helper::Mode; 3] =
    crate::app::helpers::authorized_fetch_helper::Mode::ALL;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub attribute: String,
    pub message: String,
}

impl ValidationError {
    fn new(attribute: &str, message: impl Into<String>) -> Self {
        Self {
            attribute: attribute.to_owned(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Submitted {
    pub values: IndexMap<String, String>,
    pub uploads: Vec<(String, UploadedFile)>,
}

impl Submitted {
    pub fn defines(&self, key: &str) -> bool {
        self.values.contains_key(key) || self.uploads.iter().any(|(name, _)| name == key)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
}

pub fn sha256_hex(content: &str) -> String {
    crate::vendor::hex::lower(&openssl::sha::sha256(content.as_bytes()))
}

pub const MODEL_NAME: &str = "form/admin_settings";

fn attribute_message(key: &str, kind: &str) -> String {
    crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, key, kind)
        .message(&crate::app::lib::validation_error_formatter::current_locale())
}

fn inclusion(errors: &mut Vec<ValidationError>, key: &str, value: &str, allowed: &[&str]) {
    if !allowed.contains(&value) {
        errors.push(ValidationError::new(
            key,
            attribute_message(key, "inclusion"),
        ));
    }
}

fn integer(errors: &mut Vec<ValidationError>, key: &str, value: &str) {
    if is_blank(value) {
        return;
    }
    if value.trim().parse::<i64>().is_err() {
        errors.push(ValidationError::new(
            key,
            attribute_message(key, "not_a_number"),
        ));
    }
}

fn length(errors: &mut Vec<ValidationError>, key: &str, value: &str, maximum: usize) {
    if value.chars().count() > maximum {
        errors.push(ValidationError::new(
            key,
            crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, key, "too_long")
                .counting(maximum as i64)
                .message(&crate::app::lib::validation_error_formatter::current_locale()),
        ));
    }
}

fn valid_url(value: &str) -> bool {
    let Ok(uri) = crate::vendor::addressable_uri::Uri::parse_str(value) else {
        return false;
    };
    matches!(uri.scheme(), Some("http" | "https"))
        && uri.host().is_some_and(|host| !host.is_empty())
}

pub fn split_usernames(value: &str) -> Vec<(String, String, Option<String>)> {
    value
        .split(',')
        .filter_map(|entry| {
            let trimmed = entry.trim();
            let stripped = trimmed.strip_prefix('@').unwrap_or(trimmed);
            let mut parts = stripped.splitn(2, '@');
            let username = parts.next().unwrap_or_default();
            let domain = parts.next().map(str::to_owned);
            if username.is_empty() {
                return None;
            }
            Some((entry.to_owned(), username.to_owned(), domain))
        })
        .collect()
}

async fn missing_usernames(
    pool: &PgPool,
    local_domain: &str,
    value: &str,
) -> AppResult<Vec<String>> {
    let mut missing = Vec::new();
    for (raw, username, domain) in split_usernames(value) {
        let domain = domain.filter(|domain| !domain.eq_ignore_ascii_case(local_domain));
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM accounts \
             WHERE lower(username) = lower($1) \
             AND ((domain IS NULL AND $2::text IS NULL) OR lower(domain) = lower($2)))",
        )
        .bind(&username)
        .bind(domain.as_deref())
        .fetch_one(pool)
        .await?;
        if !found {
            missing.push(raw);
        }
    }
    Ok(missing)
}

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub local_domain: &'a str,
    pub not_found: &'a str,
    pub not_found_multiple: &'a str,
    /// `authorized_fetch_mode`, which the form's `authorized_fetch` reader returns.
    pub authorized_fetch: crate::app::helpers::authorized_fetch_helper::Mode,
}

pub async fn effective(
    context: &Context<'_>,
    redis: &mut ConnectionManager,
    settings: &SettingsReader,
    form: &Submitted,
    key: &str,
) -> AppResult<String> {
    // `def authorized_fetch` replaces the attribute reader, so even a submitted value reads as
    // the effective mode.
    if key == "authorized_fetch" {
        return Ok(context.authorized_fetch.as_str().to_owned());
    }
    if let Some(value) = form.get(key) {
        return Ok(value.to_owned());
    }
    Ok(match settings.read(context.pool, redis, key).await? {
        YamlValue::Str(text) | YamlValue::Symbol(text) | YamlValue::Int(text) => text,
        YamlValue::Bool(flag) => flag.to_string(),
        YamlValue::Float(number) => number.to_string(),
        _ => String::new(),
    })
}

pub async fn validate(
    context: &Context<'_>,
    redis: &mut ConnectionManager,
    settings: &SettingsReader,
    form: &Submitted,
) -> AppResult<Vec<ValidationError>> {
    let mut errors: Vec<ValidationError> = Vec::new();

    if form.defines("registrations_mode") {
        inclusion(
            &mut errors,
            "registrations_mode",
            form.get("registrations_mode").unwrap_or_default(),
            &REGISTRATION_MODES,
        );
    }

    if form.defines("site_contact_username") || form.defines("site_contact_email") {
        for key in ["site_contact_email", "site_contact_username"] {
            let value = effective(context, redis, settings, form, key).await?;
            if is_blank(&value) {
                errors.push(ValidationError::new(key, attribute_message(key, "blank")));
            }
        }
    }

    if form.defines("site_contact_username") {
        let value = form.get("site_contact_username").unwrap_or_default();
        if !is_blank(value) {
            let entries = split_usernames(value);
            let missing = missing_usernames(context.pool, context.local_domain, value).await?;
            if !missing.is_empty() || entries.len() > 1 {
                errors.push(ValidationError::new(
                    "site_contact_username",
                    context.not_found,
                ));
            }
        }
    }

    if form.defines("bootstrap_timeline_accounts") {
        let value = form.get("bootstrap_timeline_accounts").unwrap_or_default();
        if !is_blank(value) {
            let missing = missing_usernames(context.pool, context.local_domain, value).await?;
            if !missing.is_empty() {
                errors.push(ValidationError::new(
                    "bootstrap_timeline_accounts",
                    context
                        .not_found_multiple
                        .replace("%{usernames}", &missing.join(", ")),
                ));
            }
        }
    }

    for key in ["show_domain_blocks", "show_domain_blocks_rationale"] {
        if form.defines(key) {
            inclusion(
                &mut errors,
                key,
                form.get(key).unwrap_or_default(),
                &DOMAIN_BLOCK_AUDIENCES,
            );
        }
    }

    for key in [
        "local_live_feed_access",
        "remote_live_feed_access",
        "remote_topic_feed_access",
    ] {
        if form.defines(key) {
            inclusion(
                &mut errors,
                key,
                form.get(key).unwrap_or_default(),
                &FEED_ACCESS_MODES,
            );
        }
    }

    if form.defines("local_topic_feed_access") {
        inclusion(
            &mut errors,
            "local_topic_feed_access",
            form.get("local_topic_feed_access").unwrap_or_default(),
            &ALTERNATE_FEED_ACCESS_MODES,
        );
    }

    let retention_keys = [
        "media_cache_retention_period",
        "content_cache_retention_period",
        "backups_retention_period",
    ];
    if retention_keys.iter().any(|key| form.defines(key)) {
        for key in retention_keys {
            let value = effective(context, redis, settings, form, key).await?;
            integer(&mut errors, key, &value);
        }
    }

    if form.defines("min_age") {
        integer(
            &mut errors,
            "min_age",
            form.get("min_age").unwrap_or_default(),
        );
    }

    for key in ["site_short_description", "thumbnail_description"] {
        if form.defines(key) {
            length(
                &mut errors,
                key,
                form.get(key).unwrap_or_default(),
                DESCRIPTION_LIMIT,
            );
        }
    }

    let status_page_url = effective(context, redis, settings, form, "status_page_url").await?;
    if !is_blank(&status_page_url) && !valid_url(&status_page_url) {
        errors.push(ValidationError::new("status_page_url", "is invalid"));
    }

    if form.defines("landing_page") {
        inclusion(
            &mut errors,
            "landing_page",
            form.get("landing_page").unwrap_or_default(),
            &LANDING_PAGE,
        );
    }

    for (key, file) in &form.uploads {
        for message in crate::models::site_upload::validation_messages(
            &crate::app::lib::validation_error_formatter::current_locale(),
            Some(&file.original_filename),
            Some(&file.content_type),
            Some(key),
            false,
        ) {
            errors.push(ValidationError::new(key, message));
        }
    }

    Ok(errors)
}

pub fn typecast(key: &str, value: &str) -> YamlValue {
    if BOOLEAN_KEYS.contains(&key) {
        YamlValue::Bool(value == "1")
    } else if INTEGER_KEYS.contains(&key) {
        if is_blank(value) {
            YamlValue::Str(value.to_owned())
        } else {
            YamlValue::Int(crate::vendor::ruby_coerce::to_i(value).to_string())
        }
    } else {
        YamlValue::Str(value.to_owned())
    }
}

pub async fn save_uploads(
    context: &Context<'_>,
    redis: &mut ConnectionManager,
    storage: &crate::support::paperclip::storage::Backend,
    options: &crate::support::paperclip::attachment::Options,
    form: &Submitted,
) -> AppResult<()> {
    use crate::models::site_upload::{meta_for, SiteUpload};

    for (var, file) in &form.uploads {
        let staging = tempfile::tempdir().map_err(|error| AppError::Internal(error.to_string()))?;
        let path = staging.path().join(&file.original_filename);
        let bytes = file
            .read()
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        tokio::fs::write(&path, &bytes)
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;

        let row = SiteUpload::upsert(
            context.pool,
            var,
            &file.original_filename,
            &file.content_type,
            bytes.len() as i32,
            &meta_for(&bytes),
            None,
        )
        .await?;

        let attachment = row.file_attachment();
        let processed = crate::support::paperclip::write::process_detached(&attachment, &path)
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        crate::support::paperclip::write::save(&attachment, options, &processed, storage)
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;

        if processed.blurhash.is_some() {
            sqlx::query("UPDATE site_uploads SET blurhash = $2, updated_at = now() WHERE id = $1")
                .bind(row.id)
                .bind(processed.blurhash.as_deref())
                .execute(context.pool)
                .await?;
        }

        row.clear_cache(redis).await?;
    }
    Ok(())
}

pub async fn save(
    context: &Context<'_>,
    redis: &mut ConnectionManager,
    settings: &SettingsReader,
    form: &Submitted,
) -> AppResult<()> {
    for (key, value) in &form.values {
        if !KEYS.contains(&key.as_str()) {
            continue;
        }
        if DIGEST_KEYS.contains(&key.as_str()) {
            let cache_key = format!("setting_digest_{key}");
            crate::config::cache::delete(redis, &cache_key).await?;
            if !is_blank(value) {
                crate::config::cache::write(
                    redis,
                    &cache_key,
                    &serde_json::Value::String(sha256_hex(value)),
                )
                .await?;
            }
        }
        crate::models::setting::write(
            context.pool,
            redis,
            &settings.prefix,
            key,
            &typecast(key, value),
        )
        .await?;
    }
    Ok(())
}
