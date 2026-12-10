use crate::vendor::ruby_string::is_blank;
use std::path::Path;

use sqlx::PgPool;

use crate::app::lib::request::detached;
use crate::error::AppError;
use crate::models::account::AccountRow;
use crate::models::custom_emoji::CustomEmojiRow;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::preview_card::PreviewCard;
use crate::support::paperclip::attachment::{Attachment, Options as PaperclipOptions};
use crate::support::paperclip::storage::{self, Backend};

pub const CURRENT_STORAGE_SCHEMA_VERSION: i32 = 1;
const BATCH_SIZE: i64 = 1_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub dry_run: bool,
    pub verbose: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub records: usize,
    pub styles: usize,
    pub messages: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The fog storage driver is not supported for this operation at this time")]
    FogUnsupported,
    #[error("The azure storage driver is not supported for this operation at this time")]
    AzureUnsupported,
    #[error(transparent)]
    Application(#[from] AppError),
    #[error(transparent)]
    Paperclip(#[from] crate::support::paperclip::attachment::Error),
    #[error(transparent)]
    Storage(#[from] storage::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
struct Move {
    previous: String,
    upgraded: String,
}

struct Change {
    column: &'static str,
    moves: Vec<Move>,
}

fn styles(attachment: &Attachment) -> Vec<String> {
    let mut styles = attachment.styles.keys().cloned().collect::<Vec<_>>();
    if !styles.iter().any(|style| style == "original") {
        styles.push("original".to_owned());
    }
    styles
}

fn paths(
    attachment: &Attachment,
    paperclip: &PaperclipOptions,
    style: &str,
) -> Result<Option<(String, String)>, Error> {
    let Some(previous) = attachment.path(paperclip, Some(style))? else {
        return Ok(None);
    };
    let mut upgraded = attachment.clone();
    upgraded.storage_schema_version = CURRENT_STORAGE_SCHEMA_VERSION;
    let Some(upgraded) = upgraded.path(paperclip, Some(style))? else {
        return Ok(None);
    };
    Ok(Some((previous, upgraded)))
}

async fn exists(backend: &Backend, path: &str) -> Result<bool, Error> {
    let (backend, path) = (backend.clone(), path.to_owned());
    detached(move || match &backend {
        Backend::Filesystem => Ok(Path::new(&path).exists()),
        Backend::S3(store) => Ok(store.exists(&path)?),
        Backend::Swift(_) => Err(Error::FogUnsupported),
        Backend::Azure(_) => Err(Error::AzureUnsupported),
    })
    .await
}

fn remove_empty_parents(path: &str) {
    let mut directory = Path::new(path).parent().map(Path::to_path_buf);
    while let Some(current) = directory {
        if std::fs::remove_dir(&current).is_err() {
            break;
        }
        directory = current.parent().map(Path::to_path_buf);
    }
}

fn filesystem_move(previous: &str, upgraded: &str) -> Result<(), std::io::Error> {
    let destination = Path::new(upgraded);
    std::fs::create_dir_all(destination.parent().unwrap_or_else(|| Path::new(".")))?;
    match std::fs::rename(previous, upgraded) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
            std::fs::copy(previous, upgraded)?;
            std::fs::remove_file(previous)?;
        }
        Err(error) => return Err(error),
    }
    remove_empty_parents(previous);
    Ok(())
}

async fn move_one(backend: &Backend, previous: &str, upgraded: &str) -> Result<(), Error> {
    let (backend, previous, upgraded) = (backend.clone(), previous.to_owned(), upgraded.to_owned());
    detached(move || match &backend {
        Backend::Filesystem => Ok(filesystem_move(&previous, &upgraded)?),
        Backend::S3(store) => Ok(store.move_object(&previous, &upgraded)?),
        Backend::Swift(_) => Err(Error::FogUnsupported),
        Backend::Azure(_) => Err(Error::AzureUnsupported),
    })
    .await
}

async fn rollback(backend: &Backend, moves: &[Move], summary: &mut Summary) {
    for moved in moves.iter().rev() {
        if let Err(error) = move_one(backend, &moved.upgraded, &moved.previous).await {
            summary
                .messages
                .push(format!("Error rolling back {}: {error}", moved.upgraded));
        }
    }
}

async fn migrate_attachment(
    attachment: Attachment,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
    summary: &mut Summary,
) -> Result<Option<Vec<Move>>, Error> {
    if attachment.original_filename.as_deref().is_none_or(is_blank)
        || attachment.storage_schema_version >= CURRENT_STORAGE_SCHEMA_VERSION
    {
        return Ok(None);
    }
    match backend {
        Backend::Swift(_) => return Err(Error::FogUnsupported),
        Backend::Azure(_) => return Err(Error::AzureUnsupported),
        Backend::Filesystem | Backend::S3(_) => {}
    }
    let mut moved = Vec::new();
    let mut failed = false;
    for style in styles(&attachment) {
        let Some((previous, upgraded)) = paths(&attachment, paperclip, &style)? else {
            continue;
        };
        if previous != upgraded && exists(backend, &previous).await? {
            if options.verbose {
                summary
                    .messages
                    .push(format!("Moving {previous} to {upgraded}"));
            }
            if !options.dry_run {
                match move_one(backend, &previous, &upgraded).await {
                    Ok(()) => moved.push(Move { previous, upgraded }),
                    Err(error) => {
                        summary
                            .messages
                            .push(format!("Error processing {previous}: {error}"));
                        failed = true;
                    }
                }
            }
        }
        summary.styles += 1;
    }
    if failed {
        rollback(backend, &moved, summary).await;
        Ok(None)
    } else {
        Ok(Some(moved))
    }
}

async fn save_changes(
    pool: &PgPool,
    table: &str,
    id: i64,
    changes: &[Change],
    backend: &Backend,
    options: &Options,
    summary: &mut Summary,
) -> Result<(), Error> {
    if changes.is_empty() {
        return Ok(());
    }
    summary.records += 1;
    if options.dry_run {
        return Ok(());
    }
    let assignments = changes
        .iter()
        .map(|change| format!("{}={CURRENT_STORAGE_SCHEMA_VERSION}", change.column))
        .chain(["updated_at=(now() AT TIME ZONE 'UTC')".to_owned()])
        .collect::<Vec<_>>()
        .join(",");
    let result = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {table} SET {assignments} WHERE id=$1"
    )))
    .bind(id)
    .execute(pool)
    .await;
    if let Err(error) = result {
        let moves = changes
            .iter()
            .flat_map(|change| change.moves.iter().cloned())
            .collect::<Vec<_>>();
        rollback(backend, &moves, summary).await;
        return Err(AppError::from(error).into());
    }
    Ok(())
}

async fn accounts(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
    summary: &mut Summary,
    initial_after_id: i64,
) -> Result<(), Error> {
    let mut after_id = initial_after_id;
    loop {
        let rows = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM accounts WHERE id>$1 ORDER BY id LIMIT $2",
            crate::models::account::COLUMNS
        )))
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await
        .map_err(AppError::from)?;
        if rows.is_empty() {
            return Ok(());
        }
        after_id = rows[rows.len() - 1].id;
        let length = rows.len();
        for row in rows {
            let mut changes = Vec::new();
            for (column, attachment) in [
                ("avatar_storage_schema_version", row.avatar_attachment()),
                ("header_storage_schema_version", row.header_attachment()),
            ] {
                if let Some(moves) =
                    migrate_attachment(attachment, paperclip, backend, options, summary).await?
                {
                    changes.push(Change { column, moves });
                }
            }
            save_changes(
                pool, "accounts", row.id, &changes, backend, options, summary,
            )
            .await?;
        }
        if length < BATCH_SIZE as usize {
            return Ok(());
        }
    }
}

async fn custom_emojis(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
    summary: &mut Summary,
    initial_after_id: i64,
) -> Result<(), Error> {
    let mut after_id = initial_after_id;
    loop {
        let rows = sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM custom_emojis WHERE id>$1 ORDER BY id LIMIT $2",
            crate::models::custom_emoji::COLUMNS
        )))
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await
        .map_err(AppError::from)?;
        if rows.is_empty() {
            return Ok(());
        }
        after_id = rows[rows.len() - 1].id;
        let length = rows.len();
        for row in rows {
            let changes =
                migrate_attachment(row.image_attachment(), paperclip, backend, options, summary)
                    .await?
                    .map(|moves| {
                        vec![Change {
                            column: "image_storage_schema_version",
                            moves,
                        }]
                    })
                    .unwrap_or_default();
            save_changes(
                pool,
                "custom_emojis",
                row.id,
                &changes,
                backend,
                options,
                summary,
            )
            .await?;
        }
        if length < BATCH_SIZE as usize {
            return Ok(());
        }
    }
}

async fn media_attachments(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
    summary: &mut Summary,
    initial_after_id: i64,
) -> Result<(), Error> {
    let mut after_id = initial_after_id;
    loop {
        let rows = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments WHERE id>$1 ORDER BY id LIMIT $2",
            crate::models::media_attachment::COLUMNS
        )))
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await
        .map_err(AppError::from)?;
        if rows.is_empty() {
            return Ok(());
        }
        after_id = rows[rows.len() - 1].id;
        let length = rows.len();
        for row in rows {
            let mut changes = Vec::new();
            for (column, attachment) in [
                ("file_storage_schema_version", row.file_attachment()),
                (
                    "thumbnail_storage_schema_version",
                    row.thumbnail_attachment(),
                ),
            ] {
                if let Some(moves) =
                    migrate_attachment(attachment, paperclip, backend, options, summary).await?
                {
                    changes.push(Change { column, moves });
                }
            }
            save_changes(
                pool,
                "media_attachments",
                row.id,
                &changes,
                backend,
                options,
                summary,
            )
            .await?;
        }
        if length < BATCH_SIZE as usize {
            return Ok(());
        }
    }
}

async fn preview_cards(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
    summary: &mut Summary,
    initial_after_id: i64,
) -> Result<(), Error> {
    let mut after_id = initial_after_id;
    loop {
        let rows = sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM preview_cards WHERE id>$1 ORDER BY id LIMIT $2",
            crate::models::preview_card::CARD_COLUMNS
        )))
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await
        .map_err(AppError::from)?;
        if rows.is_empty() {
            return Ok(());
        }
        after_id = rows[rows.len() - 1].id;
        let length = rows.len();
        for row in rows {
            let changes =
                migrate_attachment(row.image_attachment(), paperclip, backend, options, summary)
                    .await?
                    .map(|moves| {
                        vec![Change {
                            column: "image_storage_schema_version",
                            moves,
                        }]
                    })
                    .unwrap_or_default();
            save_changes(
                pool,
                "preview_cards",
                row.id,
                &changes,
                backend,
                options,
                summary,
            )
            .await?;
        }
        if length < BATCH_SIZE as usize {
            return Ok(());
        }
    }
}

pub async fn storage_schema(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
) -> Result<Summary, Error> {
    storage_schema_after(pool, paperclip, backend, options, i64::MIN).await
}

pub async fn storage_schema_after(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
    after_id: i64,
) -> Result<Summary, Error> {
    let mut summary = Summary::default();
    accounts(pool, paperclip, backend, options, &mut summary, after_id).await?;
    custom_emojis(pool, paperclip, backend, options, &mut summary, after_id).await?;
    media_attachments(pool, paperclip, backend, options, &mut summary, after_id).await?;
    preview_cards(pool, paperclip, backend, options, &mut summary, after_id).await?;
    Ok(summary)
}

pub fn message(summary: &Summary, dry_run: bool) -> String {
    format!(
        "Upgraded storage schema of {} records{}",
        summary.records,
        if dry_run { " (DRY RUN)" } else { "" }
    )
}
