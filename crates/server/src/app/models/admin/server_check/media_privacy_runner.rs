//! `Admin::ServerCheck::MediaPrivacyRunner`: whether the media directory or bucket can be
//! listed.

use chrono::Utc;
use serde_json::Value;
use sqlx::PgPool;

use super::result::CheckResult;
use super::runner::{Config, Context};
use crate::app::lib::request::{Environment, PreparedRequest, DEFAULT_BODY_LIMIT};
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::{Binaries, MediaAttachmentRow, COLUMNS as MEDIA_COLUMNS};
use crate::vendor::addressable_uri::Uri;

/// `run`; every exception becomes `error(data: { error: e.message })`.
pub async fn run(context: &Context<'_>) -> CheckResult {
    let outcome = match &context.storage {
        Ok(storage) => {
            if context.config.renderer.ctx.assets.use_s3 {
                run_s3(context.pool, storage, context.binaries, context.config).await
            } else {
                run_default(context.pool, storage, context.binaries, context.config).await
            }
        }
        Err(error) => Err(error.clone()),
    };
    outcome.unwrap_or_else(CheckResult::error)
}

fn privacy_error(reason: &str) -> CheckResult {
    CheckResult::pending().data([("reason", Value::String(reason.to_owned()))])
}

async fn run_default(
    pool: &PgPool,
    storage: &Storage<'_>,
    binaries: &Binaries,
    config: &Config,
) -> Result<CheckResult, String> {
    let attachment = media_attachment(pool, storage, binaries).await?;
    let full_url = crate::app::helpers::routing_helper::full_asset_url(
        &attachment
            .facts(&config.renderer.paperclip, false)
            .file_url_original,
        &config.renderer.ctx.assets,
        &config.renderer.ctx.routes,
    )
    .map_err(|error| format!("{error:?}"))?;

    let mut directory_url = Uri::parse_str(&full_url).map_err(|error| format!("{error:?}"))?;
    directory_url.set_query(None);
    let path = directory_url.path().to_owned();
    let filename = basename_after_last_slash(&path);
    directory_url.set_path(&directory_path(&path));

    let body = fetch(directory_url.to_s(), config.request_environment.clone()).await?;
    Ok(if String::from_utf8_lossy(&body).contains(&filename) {
        privacy_error(if config.renderer.ctx.assets.use_storage() {
            "upload_check_privacy_error_object_storage"
        } else {
            "upload_check_privacy_error"
        })
    } else {
        CheckResult::ok()
    })
}

async fn run_s3(
    pool: &PgPool,
    storage: &Storage<'_>,
    binaries: &Binaries,
    config: &Config,
) -> Result<CheckResult, String> {
    let options = &config.renderer.paperclip;
    let bucket_name = options.s3_bucket.as_deref().unwrap_or_default();
    let present = |value: &&str| !crate::vendor::ruby_string::is_blank(value);

    let mut urls_to_check = Vec::new();
    if let Some(alias) = options.s3_host_alias.as_deref().filter(present) {
        urls_to_check.push(format!("{}://{alias}/", options.s3_protocol));
    }
    urls_to_check.push(match config.s3_endpoint.as_deref().filter(present) {
        Some(endpoint) => format!(
            "{}/{bucket_name}/",
            endpoint.strip_suffix('/').unwrap_or(endpoint)
        ),
        None => format!(
            "{}://{}/{bucket_name}/",
            options.s3_protocol, options.s3_host_name
        ),
    });

    // `@media_attachment` is memoized across the URLs.
    let attachment = media_attachment(pool, storage, binaries).await?;
    let attachment_path = attachment
        .file_attachment()
        .path(&config.renderer.paperclip, Some("original"))
        .map_err(|error| error.to_string())?
        .unwrap_or_default();

    let mut seen: Vec<String> = Vec::new();
    for full_url in urls_to_check {
        if seen.contains(&full_url) {
            continue;
        }
        seen.push(full_url.clone());
        if let Some(result) = check_s3_listing(&full_url, &attachment_path, config).await? {
            return Ok(result);
        }
    }
    Ok(CheckResult::ok())
}

async fn check_s3_listing(
    full_url: &str,
    attachment_path: &str,
    config: &Config,
) -> Result<Option<CheckResult>, String> {
    let mut bucket_url = Uri::parse_str(full_url).map_err(|error| format!("{error:?}"))?;
    let path = bucket_url.path().to_owned();
    bucket_url.set_path(path.strip_suffix(attachment_path).unwrap_or(&path));
    bucket_url.set_query(Some(&format!(
        "max-keys=1&x-random={}",
        crate::vendor::secure_random::hex(10)
    )));

    let body = fetch(bucket_url.to_s(), config.request_environment.clone()).await?;
    Ok(String::from_utf8_lossy(&body)
        .contains("ListBucketResult")
        .then(|| privacy_error("upload_check_privacy_error_object_storage")))
}

/// `Request.new(:get, url, allow_local: true).perform { |res| res.truncated_body }`.
async fn fetch(url: String, environment: Environment) -> Result<Vec<u8>, String> {
    crate::app::lib::request::detached(move || {
        let date = Utc::now().to_rfc2822();
        let mut request = PreparedRequest::new("get", &url, &date, None, &environment)
            .map_err(|error| format!("{error:?}"))?;
        request.allow_local();
        let mut response = request
            .perform(None)
            .map_err(|error| format!("{error:?}"))?;
        response
            .truncated_body(DEFAULT_BODY_LIMIT)
            .map_err(|error| format!("{error:?}"))
    })
    .await
}

/// `directory_url.path.gsub(%r{.*/}, '')`.
fn basename_after_last_slash(path: &str) -> String {
    path.rsplit_once('/')
        .map_or_else(|| path.to_owned(), |(_, name)| name.to_owned())
}

/// `directory_url.path.gsub(%r{/[^/]+\Z}, '/')`.
fn directory_path(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((base, name)) if !name.is_empty() => format!("{base}/"),
        _ => path.to_owned(),
    }
}

const TEST_UPLOAD_JPEG: &str = "/9j/4QAiRXhpZgAATU0AKgAAAAgAAQESAAMAAAABAAYAAAA\
AAAD/2wCEAAEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBA\
QEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE\
BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAf/AABEIAAEAAgMBEQACEQEDEQH/x\
ABKAAEAAAAAAAAAAAAAAAAAAAALEAEAAAAAAAAAAAAAAAAAAAAAAQEAAAAAAAAAAAAAAAA\
AAAAAEQEAAAAAAAAAAAAAAAAAAAAA/9oADAMBAAIRAxEAPwA/8H//2Q==";

/// The representative account's media attachment, touched, or a test upload.
async fn media_attachment(
    pool: &PgPool,
    storage: &Storage<'_>,
    binaries: &Binaries,
) -> Result<MediaAttachmentRow, String> {
    let representative = crate::models::account::representative(pool)
        .await
        .map_err(|error| error.to_string())?;
    let existing = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {MEDIA_COLUMNS} FROM media_attachments WHERE account_id = $1 LIMIT 1"
    )))
    .bind(representative.id)
    .fetch_optional(pool)
    .await
    .map_err(|error| error.to_string())?;

    if let Some(attachment) = existing {
        sqlx::query(
            "UPDATE media_attachments SET updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(attachment.id)
        .execute(pool)
        .await
        .map_err(|error| error.to_string())?;
        return Ok(attachment);
    }

    let file = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    tokio::fs::write(
        file.path(),
        crate::vendor::base64::decode64(TEST_UPLOAD_JPEG),
    )
    .await
    .map_err(|error| error.to_string())?;
    MediaAttachmentRow::create_local(
        pool,
        storage,
        binaries,
        &crate::models::media_attachment::NewLocalMediaAttachment {
            id: None,
            account_id: representative.id,
            file: Some((file.path(), "test-upload.jpg")),
            thumbnail: None,
            description: None,
            focus: None,
            delay_processing: false,
        },
    )
    .await
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_path_split_matches_the_upstream_substitutions() {
        let path = "/system/media_attachments/files/000/000/001/original/probe.jpg";
        assert_eq!(basename_after_last_slash(path), "probe.jpg");
        assert_eq!(
            directory_path(path),
            "/system/media_attachments/files/000/000/001/original/"
        );
        assert_eq!(basename_after_last_slash("probe.jpg"), "probe.jpg");
        assert_eq!(directory_path("probe.jpg"), "probe.jpg");
        assert_eq!(basename_after_last_slash("/original/"), "");
        assert_eq!(directory_path("/original/"), "/original/");
    }
}
