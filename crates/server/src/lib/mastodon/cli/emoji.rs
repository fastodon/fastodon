use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tar::{Archive, Builder, Header};

use crate::error::AppError;
use crate::models::concerns::attachmentable::Storage;
use crate::models::custom_emoji::{CustomEmojiRow, NewCustomEmoji, UploadError};
use crate::models::custom_emoji_category::CustomEmojiCategory;
use crate::support::paperclip::write;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportOptions {
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub overwrite: bool,
    pub unlisted: bool,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportOptions {
    pub category: Option<String>,
    pub overwrite: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PurgeOptions {
    pub remote_only: bool,
    pub suspended_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub imported: usize,
    pub skipped: usize,
    pub failed: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub exported: usize,
    pub entries: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Archive already exists! Use '--overwrite' to overwrite it!")]
    ArchiveExists,
    #[error("Unable to find category '{0}'!")]
    CategoryNotFound(String),
    #[error("archive entry has no file name")]
    MissingFileName,
    #[error("archive entry name is not valid UTF-8")]
    InvalidEntryName,
    #[error("emoji image is missing from storage: {0}")]
    MissingStoredImage(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Application(#[from] AppError),
    #[error(transparent)]
    Upload(#[from] UploadError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Paperclip(#[from] write::Error),
}

fn entry_name(path: &Path) -> Result<String, Error> {
    path.file_name()
        .ok_or(Error::MissingFileName)?
        .to_str()
        .map(str::to_owned)
        .ok_or(Error::InvalidEntryName)
}

fn supported(name: &str) -> bool {
    name.ends_with(".png") || name.ends_with(".gif")
}

fn content_type(name: &str) -> &'static str {
    if name.ends_with(".gif") {
        "image/gif"
    } else {
        "image/png"
    }
}

fn failure_message(error: &UploadError) -> String {
    match error {
        UploadError::Application(AppError::Validation(message)) => message
            .split(", ")
            .filter_map(|message| message.strip_prefix("Image "))
            .collect::<Vec<_>>()
            .join(", "),
        UploadError::Attachment(error) => match error {
            crate::models::concerns::attachmentable::Error::Dimensions(message) => message.clone(),
            crate::models::concerns::attachmentable::Error::NoFileName => {
                "Image can't be blank".to_owned()
            }
            crate::models::concerns::attachmentable::Error::SpoofedMediaType => {
                crate::models::concerns::attachmentable::SPOOFED_MEDIA_TYPE_MESSAGE.to_owned()
            }
        },
        error => error.to_string(),
    }
}

pub async fn import(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    path: &Path,
    options: &ImportOptions,
    storage: &Storage<'_>,
) -> Result<ImportSummary, Error> {
    let category_id = match options.category.as_deref() {
        Some(name) => Some(
            CustomEmojiCategory::find_or_create_by_name(pool, name)
                .await?
                .id,
        ),
        None => None,
    };
    let (sender, mut entries) = mpsc::channel(1);
    let source = path.to_path_buf();
    let reader = tokio::task::spawn_blocking(move || {
        if let Err(error) = read_import_entries(&source, &sender) {
            let _ = sender.blocking_send(Err(error));
        }
    });
    let mut summary = ImportSummary::default();
    while let Some(entry) = entries.recv().await {
        let ImportEntry {
            full_name,
            file_name,
            stem,
            bytes,
        } = entry?;
        let shortcode = format!(
            "{}{}{}",
            options.prefix.as_deref().unwrap_or_default(),
            stem,
            options.suffix.as_deref().unwrap_or_default()
        );
        let existing = CustomEmojiRow::find_local_case_insensitive(pool, &shortcode).await?;
        if existing.is_some() && !options.overwrite {
            summary.skipped += 1;
            continue;
        }
        let staging = tempfile::tempdir()?;
        let staged = staging.path().join("image");
        tokio::fs::write(&staged, &bytes).await?;
        let upload = crate::models::custom_emoji::ImageUpload {
            path: &staged,
            original_file_name: &file_name,
            claimed_content_type: content_type(&file_name),
        };
        let result = match existing {
            Some(emoji) => {
                emoji
                    .replace_from_upload(
                        pool,
                        redis,
                        &upload,
                        category_id,
                        !options.unlisted,
                        storage,
                    )
                    .await
            }
            None => {
                CustomEmojiRow::create_from_upload(
                    pool,
                    redis,
                    NewCustomEmoji {
                        shortcode,
                        domain: None,
                        category_id,
                        disabled: false,
                        visible_in_picker: !options.unlisted,
                        image_content_type: None,
                        image_file_name: None,
                        image_file_size: None,
                        image_remote_url: None,
                        image_storage_schema_version: None,
                        image_updated_at: None,
                        uri: None,
                    },
                    &upload,
                    storage,
                )
                .await
            }
        };
        match result {
            Ok(_) => summary.imported += 1,
            Err(error) => summary.failed.push((full_name, failure_message(&error))),
        }
    }
    join(reader).await;
    Ok(summary)
}

struct ImportEntry {
    full_name: String,
    file_name: String,
    stem: String,
    bytes: Vec<u8>,
}

fn read_import_entries(
    path: &Path,
    sender: &mpsc::Sender<Result<ImportEntry, Error>>,
) -> Result<(), Error> {
    let file = File::open(path)?;
    let mut archive = Archive::new(GzDecoder::new(file));
    for entry in archive.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path()?.into_owned();
        let full_name = path.to_str().ok_or(Error::InvalidEntryName)?.to_owned();
        if !supported(&full_name) {
            continue;
        }
        let file_name = entry_name(&path)?;
        let stem = Path::new(&file_name)
            .file_stem()
            .and_then(|value| value.to_str())
            .ok_or(Error::InvalidEntryName)?
            .to_owned();
        if stem.starts_with("._") {
            continue;
        }
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut entry, &mut bytes)?;
        let entry = ImportEntry {
            full_name,
            file_name,
            stem,
            bytes,
        };
        if sender.blocking_send(Ok(entry)).is_err() {
            break;
        }
    }
    Ok(())
}

async fn join<T>(task: JoinHandle<T>) -> T {
    match task.await {
        Ok(value) => value,
        Err(error) => std::panic::resume_unwind(error.into_panic()),
    }
}

async fn export_rows(
    pool: &PgPool,
    category: Option<&CustomEmojiCategory>,
) -> Result<Vec<CustomEmojiRow>, sqlx::Error> {
    let query = match category {
        Some(_) => format!(
            "SELECT {} FROM custom_emojis WHERE category_id=$1 ORDER BY id ASC",
            crate::models::custom_emoji::COLUMNS
        ),
        None => format!(
            "SELECT {} FROM custom_emojis WHERE domain IS NULL ORDER BY id ASC",
            crate::models::custom_emoji::COLUMNS
        ),
    };
    match category {
        Some(category) => {
            sqlx::query_as(sqlx::AssertSqlSafe(&*query))
                .bind(category.id)
                .fetch_all(pool)
                .await
        }
        None => {
            sqlx::query_as(sqlx::AssertSqlSafe(&*query))
                .fetch_all(pool)
                .await
        }
    }
}

pub async fn export(
    pool: &PgPool,
    path: &Path,
    options: &ExportOptions,
    paperclip: &crate::support::paperclip::attachment::Options,
    store: &crate::support::paperclip::storage::Backend,
) -> Result<ExportSummary, Error> {
    let destination = path.join("export.tar.gz");
    let exists = tokio::fs::metadata(&destination)
        .await
        .is_ok_and(|metadata| metadata.is_file());
    if exists && !options.overwrite {
        return Err(Error::ArchiveExists);
    }
    let category = match options.category.as_deref() {
        Some(name) => Some(
            CustomEmojiCategory::find_by_name(pool, name)
                .await?
                .ok_or_else(|| Error::CategoryNotFound(name.to_owned()))?,
        ),
        None => None,
    };
    let rows = export_rows(pool, category.as_ref()).await?;
    let mut archive = ExportArchive::create(destination).await?;
    let mut summary = ExportSummary {
        exported: 0,
        entries: Vec::new(),
    };
    for emoji in rows {
        let original = emoji.image_file_name.as_deref().unwrap_or_default();
        let extension = Path::new(original)
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| format!(".{value}"))
            .unwrap_or_default();
        let name = format!("{}{}", emoji.shortcode, extension);
        let bytes = write::read(&emoji.image_attachment(), paperclip, None, store)
            .await?
            .ok_or_else(|| Error::MissingStoredImage(emoji.shortcode.clone()))?;
        archive.send(ExportEntry::File { name, bytes }).await?;
        summary.entries.push(emoji.shortcode);
        summary.exported += 1;
    }
    archive.send(ExportEntry::Finish).await?;
    archive.finish().await?;
    Ok(summary)
}

enum ExportEntry {
    File { name: String, bytes: Vec<u8> },
    Finish,
}

struct ExportArchive {
    sender: mpsc::Sender<ExportEntry>,
    writer: Option<JoinHandle<Result<(), Error>>>,
}

impl ExportArchive {
    async fn create(destination: PathBuf) -> Result<Self, Error> {
        let (temporary, builder) = crate::app::lib::request::detached({
            let destination = destination.clone();
            move || -> Result<_, Error> {
                let parent = destination.parent().unwrap_or_else(|| Path::new("."));
                let temporary = tempfile::NamedTempFile::new_in(parent)?;
                let builder =
                    Builder::new(GzEncoder::new(temporary.reopen()?, Compression::default()));
                Ok((temporary, builder))
            }
        })
        .await?;
        let (sender, mut entries) = mpsc::channel(1);
        let writer = tokio::task::spawn_blocking(move || {
            let mut builder = builder;
            while let Some(entry) = entries.blocking_recv() {
                match entry {
                    ExportEntry::File { name, bytes } => {
                        let mut header = Header::new_gnu();
                        header.set_size(bytes.len() as u64);
                        header.set_mode(0o644);
                        header.set_cksum();
                        builder.append_data(&mut header, &name, bytes.as_slice())?;
                    }
                    ExportEntry::Finish => {
                        builder.finish()?;
                        let encoder = builder.into_inner()?;
                        encoder.finish()?;
                        temporary
                            .persist(&destination)
                            .map_err(|error| error.error)?;
                        return Ok(());
                    }
                }
            }
            Ok(())
        });
        Ok(Self {
            sender,
            writer: Some(writer),
        })
    }

    async fn send(&mut self, entry: ExportEntry) -> Result<(), Error> {
        if self.sender.send(entry).await.is_ok() {
            return Ok(());
        }
        match self.writer.take() {
            Some(writer) => join(writer).await.and(Err(writer_stopped())),
            None => Err(writer_stopped()),
        }
    }

    async fn finish(self) -> Result<(), Error> {
        drop(self.sender);
        match self.writer {
            Some(writer) => join(writer).await,
            None => Err(writer_stopped()),
        }
    }
}

fn writer_stopped() -> Error {
    Error::Io(io::Error::other("export archive writer stopped"))
}

async fn purge_rows(pool: &PgPool, options: PurgeOptions) -> Result<Vec<CustomEmojiRow>, Error> {
    let tail = if options.suspended_only {
        "WHERE EXISTS (SELECT 1 FROM domain_blocks WHERE domain_blocks.severity=1 AND \
         (custom_emojis.domain=domain_blocks.domain OR \
          custom_emojis.domain ILIKE ('%.' || replace(replace(replace(domain_blocks.domain, \
          '\\', '\\\\'), '%', '\\%'), '_', '\\_')) ESCAPE '\\'))"
    } else if options.remote_only {
        "WHERE domain IS NOT NULL"
    } else {
        ""
    };
    Ok(
        sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM custom_emojis {tail} ORDER BY id ASC",
            crate::models::custom_emoji::COLUMNS
        )))
        .fetch_all(pool)
        .await?,
    )
}

pub async fn purge(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    options: PurgeOptions,
    storage: &Storage<'_>,
) -> Result<(), Error> {
    for emoji in purge_rows(pool, options).await? {
        emoji.destroy(pool, redis, storage).await?;
    }
    Ok(())
}

pub fn import_message(summary: &ImportSummary) -> String {
    format!(
        "Imported {}, skipped {}, failed to import {}",
        summary.imported,
        summary.skipped,
        summary.failed.len()
    )
}

pub fn import_output(summary: &ImportSummary) -> String {
    let mut output = String::new();
    for (name, message) in &summary.failed {
        output.push_str(&format!("Failure/Error: {name}\n    {message}\n"));
    }
    output.push_str(&import_message(summary));
    output.push('\n');
    output
}

pub fn export_output(summary: &ExportSummary) -> String {
    let mut output = summary
        .entries
        .iter()
        .map(|shortcode| format!("Adding '{shortcode}'...\n"))
        .collect::<String>();
    output.push_str(&format!("Exported {}\n", summary.exported));
    output
}

pub fn export_path(path: &Path) -> PathBuf {
    path.join("export.tar.gz")
}
