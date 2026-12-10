use std::io::Write;

use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::backup::Backup;
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::StatusRow;

pub const CHUNK_SIZE: usize = 1024 * 1024;

pub const STREAM_ACTOR: &str = "actor.json";

pub const STREAM_BOOKMARKS: &str = "bookmarks.json";

pub const STREAM_LIKES: &str = "likes.json";

pub const STREAM_OUTBOX: &str = "outbox.json";

const BATCH_SIZE: i64 = 1_000;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    backup: &Backup,
    account: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive_id: &str,
) -> AppResult<Backup> {
    let staging = tempfile::tempdir()
        .map_err(|error| AppError::Internal(format!("backup staging: {error}")))?;
    let archive_path = staging.path().join(format!("{archive_id}.zip"));

    build_zip_file(pool, redis, storage, account, renderer, &archive_path).await?;

    attach_dump(pool, storage, backup, &archive_path, archive_id).await
}

pub fn collection_skeleton(id: &str, size: Option<i64>, with_context: bool) -> (String, String) {
    let mut document = ap_serializer::render(&ap_serializer::collection(&Collection {
        id: Some(id.to_owned()),
        ordered: true,
        size,
        items: Some(Vec::new()),
        ..Collection::default()
    }));

    if with_context {
        if let Value::Object(map) = &mut document {
            map.shift_insert(
                0,
                "@context".to_owned(),
                crate::app::lib::activitypub::full_context(),
            );
        }
    }

    if let Value::Object(map) = &mut document {
        map.insert(
            "orderedItems".to_owned(),
            Value::Array(vec![Value::String("!PLACEHOLDER!".to_owned())]),
        );
    }

    let rendered = crate::vendor::active_support_json::encode(&document);
    let needle = "\"!PLACEHOLDER!\"";
    match rendered.split_once(needle) {
        Some((prepend, append)) => (prepend.to_owned(), append.to_owned()),
        None => (rendered, String::new()),
    }
}

enum Entry {
    Start(String),
    Write(Vec<u8>),
    File { name: String, bytes: Vec<u8> },
}

struct Archive {
    sender: mpsc::Sender<Entry>,
    writer: Option<JoinHandle<AppResult<()>>>,
}

impl Archive {
    fn create(path: &std::path::Path) -> Self {
        let path = path.to_path_buf();
        let (sender, mut receiver) = mpsc::channel(16);
        let writer = tokio::task::spawn_blocking(move || {
            let file = std::fs::File::create(&path).map_err(io_error)?;
            let mut zip = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            while let Some(entry) = receiver.blocking_recv() {
                match entry {
                    Entry::Start(name) => zip.start_file(name, options).map_err(zip_error)?,
                    Entry::Write(bytes) => zip.write_all(&bytes).map_err(io_error)?,
                    Entry::File { name, bytes } => write_file(&mut zip, options, &name, &bytes),
                }
            }
            zip.finish().map_err(zip_error)?;
            Ok(())
        });
        Self {
            sender,
            writer: Some(writer),
        }
    }

    async fn start_file(&mut self, name: &str) -> AppResult<()> {
        self.send(Entry::Start(name.to_owned())).await
    }

    async fn write(&mut self, bytes: impl Into<Vec<u8>>) -> AppResult<()> {
        self.send(Entry::Write(bytes.into())).await
    }

    async fn add_file(&mut self, name: &str, bytes: Vec<u8>) -> AppResult<()> {
        self.send(Entry::File {
            name: name.to_owned(),
            bytes,
        })
        .await
    }

    async fn send(&mut self, entry: Entry) -> AppResult<()> {
        if self.sender.send(entry).await.is_ok() {
            return Ok(());
        }
        match self.writer.take() {
            Some(writer) => join(writer).await.and(Err(writer_stopped())),
            None => Err(writer_stopped()),
        }
    }

    async fn finish(self) -> AppResult<()> {
        drop(self.sender);
        match self.writer {
            Some(writer) => join(writer).await,
            None => Err(writer_stopped()),
        }
    }
}

async fn join(writer: JoinHandle<AppResult<()>>) -> AppResult<()> {
    match writer.await {
        Ok(result) => result,
        Err(error) => std::panic::resume_unwind(error.into_panic()),
    }
}

fn writer_stopped() -> AppError {
    AppError::Internal("backup archive: writer stopped".to_owned())
}

fn write_file<W: std::io::Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    options: zip::write::SimpleFileOptions,
    name: &str,
    bytes: &[u8],
) {
    if zip.start_file(name, options).is_err() {
        tracing::warn!("Could not backup file {name}");
        return;
    }
    for chunk in bytes.chunks(CHUNK_SIZE) {
        if zip.write_all(chunk).is_err() {
            tracing::warn!("Could not backup file {name}");
            return;
        }
    }
}

async fn build_zip_file(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    account: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive_path: &std::path::Path,
) -> AppResult<()> {
    let mut archive = Archive::create(archive_path);

    dump_outbox(pool, redis, account, renderer, &mut archive).await?;
    dump_media_attachments(pool, storage, account, &mut archive).await?;
    dump_likes(pool, account, renderer, &mut archive).await?;
    dump_bookmarks(pool, account, renderer, &mut archive).await?;
    dump_actor(pool, redis, storage, account, renderer, &mut archive).await?;

    archive.finish().await
}

async fn dump_outbox(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive: &mut Archive,
) -> AppResult<()> {
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM statuses WHERE deleted_at IS NULL AND account_id = $1",
    )
    .bind(account.id)
    .fetch_one(pool)
    .await?;

    let (prepend, append) = collection_skeleton(STREAM_OUTBOX, Some(total), true);

    archive.start_file(STREAM_OUTBOX).await?;
    archive.write(prepend).await?;

    let mut after_id = 0_i64;
    let mut batch_index = 0_usize;
    loop {
        let statuses = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM statuses \
             WHERE deleted_at IS NULL AND account_id = $1 AND id > $2 \
             ORDER BY id ASC LIMIT $3",
            crate::models::status::COLUMNS
        )))
        .bind(account.id)
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if statuses.is_empty() {
            break;
        }
        after_id = statuses[statuses.len() - 1].id;

        if batch_index > 0 {
            archive.write(b",").await?;
        }
        batch_index += 1;

        let mut rendered = Vec::with_capacity(statuses.len());
        for status in &statuses {
            let doc = if status.reblog_of_id.is_some() {
                crate::app::serializers::ap_hydrate::announce_note(
                    pool,
                    redis,
                    renderer,
                    status,
                    chrono::Utc::now(),
                )
                .await?
            } else {
                crate::app::serializers::ap_hydrate::create_note(
                    pool,
                    redis,
                    renderer,
                    status,
                    chrono::Utc::now(),
                )
                .await?
            };
            let mut item = ap_serializer::render(&doc);
            if let Value::Object(map) = &mut item {
                map.shift_remove("@context");
            }
            rewrite_attachment_urls(&mut item);
            rendered.push(crate::vendor::active_support_json::encode(&item));
        }

        archive.write(rendered.join(",")).await?;
    }

    archive.write(append).await?;
    Ok(())
}

pub fn rewrite_attachment_urls(item: &mut Value) {
    if item.get("type").and_then(Value::as_str) == Some("Announce") {
        return;
    }

    let Some(attachments) = item
        .get_mut("object")
        .and_then(|object| object.get_mut("attachment"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };

    for attachment in attachments {
        let Some(url) = attachment.get("url").and_then(Value::as_str) else {
            continue;
        };
        let path = crate::vendor::addressable_uri::Uri::parse_str(url)
            .map(|parsed| parsed.path().to_owned())
            .unwrap_or_else(|_| url.to_owned());
        let stripped = path.strip_prefix("/system/").unwrap_or(&path).to_owned();
        if let Value::Object(map) = attachment {
            map.insert("url".to_owned(), Value::String(stripped));
        }
    }
}

async fn dump_media_attachments(
    pool: &PgPool,
    storage: &Storage<'_>,
    account: &AccountRow,
    archive: &mut Archive,
) -> AppResult<()> {
    let mut after_id = 0_i64;
    loop {
        let attachments = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments \
             WHERE account_id = $1 AND file_file_name IS NOT NULL AND id > $2 \
             ORDER BY id ASC LIMIT $3",
            crate::models::media_attachment::COLUMNS
        )))
        .bind(account.id)
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if attachments.is_empty() {
            return Ok(());
        }
        after_id = attachments[attachments.len() - 1].id;

        for attachment in &attachments {
            let paperclip = attachment.file_attachment();
            let Ok(Some(path)) = paperclip.path(storage.options, None) else {
                continue;
            };
            let path = strip_system_prefix(&path);
            download_to_zip(storage, &paperclip, &path, archive).await?;
        }
    }
}

pub fn strip_system_prefix(path: &str) -> String {
    let without_system = match path.find("/system/") {
        Some(index) => &path[index + "/system/".len()..],
        None => path,
    };
    without_system.trim_start_matches('/').to_owned()
}

async fn dump_likes(
    pool: &PgPool,
    account: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive: &mut Archive,
) -> AppResult<()> {
    dump_status_uris(pool, account, renderer, archive, STREAM_LIKES, "favourites").await
}

async fn dump_bookmarks(
    pool: &PgPool,
    account: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive: &mut Archive,
) -> AppResult<()> {
    dump_status_uris(
        pool,
        account,
        renderer,
        archive,
        STREAM_BOOKMARKS,
        "bookmarks",
    )
    .await
}

async fn dump_status_uris(
    pool: &PgPool,
    account: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive: &mut Archive,
    stream: &str,
    table: &str,
) -> AppResult<()> {
    let (prepend, append) = collection_skeleton(stream, None, false);

    archive.start_file(stream).await?;
    archive.write(prepend).await?;

    let columns = crate::models::status::QUALIFIED_COLUMNS;

    let mut after_id = 0_i64;
    let mut batch_index = 0_usize;
    loop {
        let statuses = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {columns} FROM statuses \
             INNER JOIN {table} ON {table}.status_id = statuses.id \
             WHERE statuses.deleted_at IS NULL AND {table}.account_id = $1 \
               AND statuses.id > $2 \
             ORDER BY statuses.id ASC LIMIT $3"
        )))
        .bind(account.id)
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if statuses.is_empty() {
            break;
        }
        after_id = statuses[statuses.len() - 1].id;

        if batch_index > 0 {
            archive.write(b",").await?;
        }
        batch_index += 1;

        let author_ids: Vec<i64> = statuses.iter().map(|status| status.account_id).collect();
        let authors = crate::models::account::find_many(pool, &author_ids).await?;
        let mut rendered = Vec::with_capacity(statuses.len());
        for (status, author) in statuses.iter().zip(&authors) {
            let status_ref = crate::app::lib::inline_renderer::status_ref(status, author, None);
            rendered.push(crate::vendor::active_support_json::encode(
                &match ap_serializer::status_uri(&renderer.ctx, &status_ref) {
                    Some(uri) => Value::String(uri),
                    None => Value::Null,
                },
            ));
        }

        archive.write(rendered.join(",")).await?;
    }

    archive.write(append).await?;
    Ok(())
}

async fn dump_actor(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    account: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    archive: &mut Archive,
) -> AppResult<()> {
    let actor = crate::app::serializers::ap_hydrate::actor(
        pool,
        redis,
        renderer,
        account,
        &renderer.tag_manager.local_domain,
    )
    .await?;
    let mut actor = ap_serializer::render(&ap_serializer::actor(&renderer.ctx, &actor));

    let avatar = account.avatar_attachment();
    let header = account.header_attachment();

    let avatar_name = actor
        .get("icon")
        .and_then(|icon| icon.get("url"))
        .and_then(Value::as_str)
        .map(|url| format!("avatar{}", extension_of(url)));
    let header_name = actor
        .get("image")
        .and_then(|image| image.get("url"))
        .and_then(Value::as_str)
        .map(|url| format!("header{}", extension_of(url)));

    if let Value::Object(map) = &mut actor {
        if let (Some(name), Some(Value::Object(icon))) = (&avatar_name, map.get_mut("icon")) {
            icon.insert("url".to_owned(), Value::String(name.clone()));
        }
        if let (Some(name), Some(Value::Object(image))) = (&header_name, map.get_mut("image")) {
            image.insert("url".to_owned(), Value::String(name.clone()));
        }
        map.insert("outbox".to_owned(), Value::String(STREAM_OUTBOX.to_owned()));
        map.insert("likes".to_owned(), Value::String(STREAM_LIKES.to_owned()));
        map.insert(
            "bookmarks".to_owned(),
            Value::String(STREAM_BOOKMARKS.to_owned()),
        );
    }

    if account.avatar_file_name.is_some() {
        if let Ok(Some(path)) = avatar.path(storage.options, None) {
            let name = format!("avatar{}", extension_of(&path));
            download_to_zip(storage, &avatar, &name, archive).await?;
        }
    }
    if account.header_file_name.is_some() {
        if let Ok(Some(path)) = header.path(storage.options, None) {
            let name = format!("header{}", extension_of(&path));
            download_to_zip(storage, &header, &name, archive).await?;
        }
    }

    archive.start_file(STREAM_ACTOR).await?;
    archive
        .write(crate::vendor::active_support_json::encode(&actor))
        .await?;

    Ok(())
}

pub fn extension_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(index) if index > 0 => name[index..].to_owned(),
        _ => String::new(),
    }
}

async fn download_to_zip(
    storage: &Storage<'_>,
    attachment: &crate::support::paperclip::attachment::Attachment,
    filename: &str,
    archive: &mut Archive,
) -> AppResult<()> {
    let Ok(Some(bytes)) =
        crate::support::paperclip::write::read(attachment, storage.options, None, storage.store)
            .await
    else {
        tracing::warn!("Could not backup file {filename}");
        return Ok(());
    };
    archive.add_file(filename, bytes).await
}

async fn attach_dump(
    pool: &PgPool,
    storage: &Storage<'_>,
    backup: &Backup,
    archive_path: &std::path::Path,
    archive_id: &str,
) -> AppResult<Backup> {
    let filename = format!("{archive_id}.zip");
    let detected =
        crate::support::paperclip::content_type_detector::detect_detached(archive_path).await;
    let prepared = crate::models::concerns::attachmentable::prepare_attachment_detached(
        archive_path,
        &filename,
        &detected,
        false,
    )
    .await
    .map_err(|error| AppError::Validation(format!("{error:?}")))?;

    let mut candidate = backup.clone();
    candidate.dump_content_type = Some(prepared.content_type.clone());
    candidate.dump_file_name = Some(prepared.file_name.clone());
    candidate.dump_file_size = Some(i64::from(prepared.file_size));
    candidate.dump_updated_at = Some(chrono::Utc::now().naive_utc());

    if let Some(error) =
        crate::models::backup::validate(candidate.dump_content_type.as_deref()).first()
    {
        return Err(crate::app::lib::validation_error_formatter::validation(
            &error.entries(),
        ));
    }

    let attachment = candidate.dump_attachment();
    let processed = crate::support::paperclip::write::process_detached(&attachment, archive_path)
        .await
        .map_err(|error| AppError::Internal(format!("{error:?}")))?;
    crate::support::paperclip::write::save(&attachment, storage.options, &processed, storage.store)
        .await
        .map_err(|error| AppError::Internal(format!("{error:?}")))?;

    Ok(sqlx::query_as::<_, Backup>(sqlx::AssertSqlSafe(format!(
        "UPDATE backups SET dump_content_type = $2, dump_file_name = $3, dump_file_size = $4, \
         dump_updated_at = $5, processed = TRUE, updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1 RETURNING {}",
        crate::models::backup::COLUMNS
    )))
    .bind(backup.id)
    .bind(&prepared.content_type)
    .bind(&prepared.file_name)
    .bind(i64::from(prepared.file_size))
    .bind(candidate.dump_updated_at)
    .fetch_one(pool)
    .await?)
}

fn zip_error(error: zip::result::ZipError) -> AppError {
    AppError::Internal(format!("backup archive: {error}"))
}

fn io_error(error: std::io::Error) -> AppError {
    AppError::Internal(format!("backup archive: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_prefix_and_leading_slashes_are_dropped() {
        assert_eq!(
            strip_system_prefix("/system/media_attachments/files/1/original/x.png"),
            "media_attachments/files/1/original/x.png"
        );
        assert_eq!(
            strip_system_prefix("/var/lib/app/public/system/a/b.png"),
            "a/b.png"
        );
        assert_eq!(strip_system_prefix("///a/b.png"), "a/b.png");
    }

    #[test]
    fn the_extension_comes_from_the_basename_only() {
        assert_eq!(extension_of("https://x/a.b/avatar.png"), ".png");
        assert_eq!(extension_of("avatar"), "");
        assert_eq!(extension_of("/a/.hidden"), "");
    }
}
