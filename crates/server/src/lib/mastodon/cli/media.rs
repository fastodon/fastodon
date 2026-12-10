use crate::vendor::ruby_string::is_blank;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, TimeDelta, Utc};
use futures_util::{stream, StreamExt};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::request::detached;
use crate::models::account::{AccountRow, COLUMNS as ACCOUNT_COLUMNS};
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::{MediaAttachmentRow, COLUMNS as MEDIA_COLUMNS};
use crate::support::paperclip::attachment::{Attachment, Options as PaperclipOptions};
use crate::support::paperclip::storage::Backend;

const BATCH_SIZE: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, clap::Args)]
pub struct RemoveOptions {
    #[arg(short = 'd', long, default_value_t = 7.0, allow_hyphen_values = true)]
    pub days: f64,
    #[arg(long)]
    pub prune_profiles: bool,
    #[arg(long)]
    pub remove_headers: bool,
    #[arg(long)]
    pub include_follows: bool,
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    pub concurrency: i64,
    #[arg(short = 'v', long)]
    pub verbose: bool,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long)]
    pub keep_interacted: bool,
}

impl Default for RemoveOptions {
    fn default() -> Self {
        Self {
            days: 7.0,
            prune_profiles: false,
            remove_headers: false,
            include_follows: false,
            concurrency: 5,
            verbose: false,
            dry_run: false,
            keep_interacted: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoveSummary {
    pub visited: usize,
    pub removed: usize,
    pub bytes: i64,
    pub profile_mode: bool,
    pub errors: Vec<(i64, String)>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("--prune-profiles and --remove-headers should not be specified simultaneously")]
    ConflictingProfileModes,
    #[error("--include-follows can only be used with --prune-profiles or --remove-headers")]
    IncludeFollowsWithoutProfiles,
    #[error("Cannot run with this concurrency setting, must be at least 1")]
    InvalidConcurrency,
    #[error("invalid number of days")]
    InvalidDays,
    #[error("The fog storage driver is not supported for this operation at this time")]
    FogUnsupported,
    #[error("The azure storage driver is not supported for this operation at this time")]
    AzureUnsupported,
    #[error("invalid storage prefix")]
    InvalidPrefix,
    #[error("Not a media URL")]
    NotMediaUrl,
    #[error("Cannot find corresponding model: {0}")]
    UnknownModel(String),
    #[error("Cannot find corresponding record")]
    MissingRecord,
    #[error("No public URL for this type of record")]
    NoPublicUrl,
    #[error("Invalid URL")]
    InvalidUrl,
    #[error("No such account")]
    NoAccount,
    #[error("Specify the source of media attachments")]
    NoRefreshSource,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
    #[error(transparent)]
    Paperclip(#[from] crate::support::paperclip::attachment::Error),
    #[error(transparent)]
    Write(#[from] crate::support::paperclip::write::Error),
    #[error(transparent)]
    Storage(#[from] crate::support::paperclip::storage::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
}

pub fn validate_remove(options: &RemoveOptions) -> Result<(), Error> {
    if options.prune_profiles && options.remove_headers {
        return Err(Error::ConflictingProfileModes);
    }
    if options.include_follows && !(options.prune_profiles || options.remove_headers) {
        return Err(Error::IncludeFollowsWithoutProfiles);
    }
    if options.concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    if !options.days.is_finite() {
        return Err(Error::InvalidDays);
    }
    Ok(())
}

fn cutoff(days: f64, now: DateTime<Utc>) -> Result<DateTime<Utc>, Error> {
    let milliseconds = days * 86_400_000.0;
    if !milliseconds.is_finite() || milliseconds < i64::MIN as f64 || milliseconds > i64::MAX as f64
    {
        return Err(Error::InvalidDays);
    }
    now.checked_sub_signed(TimeDelta::milliseconds(milliseconds as i64))
        .ok_or(Error::InvalidDays)
}

async fn profile_rows(
    pool: &PgPool,
    before: DateTime<Utc>,
) -> Result<Vec<AccountRow>, sqlx::Error> {
    sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE domain IS NOT NULL \
         AND last_webfingered_at <= $1 AND updated_at <= $1 ORDER BY id"
    )))
    .bind(before.naive_utc())
    .fetch_all(pool)
    .await
}

async fn has_follow(pool: &PgPool, id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM follows WHERE account_id=$1 OR target_account_id=$1)",
    )
    .bind(id)
    .fetch_one(pool)
    .await
}

async fn prune_profile(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    account: &AccountRow,
    prune_avatar: bool,
    redis: Option<&mut ConnectionManager>,
) -> Result<(), Error> {
    crate::support::paperclip::write::destroy(&account.header_attachment(), paperclip, backend)
        .await?;
    sqlx::query(
        "UPDATE accounts SET header_content_type=NULL,header_file_name=NULL,header_file_size=NULL,
         header_updated_at=NULL,updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1",
    )
    .bind(account.id)
    .execute(pool)
    .await?;
    if prune_avatar {
        crate::support::paperclip::write::destroy(&account.avatar_attachment(), paperclip, backend)
            .await?;
        sqlx::query(
            "UPDATE accounts SET avatar_content_type=NULL,avatar_file_name=NULL,avatar_file_size=NULL,
             avatar_updated_at=NULL,updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1",
        )
        .bind(account.id)
        .execute(pool)
        .await?;
    }
    if let Some(redis) = redis {
        account
            .announce_to_subscribed_fasp(
                redis,
                crate::models::account::FaspLifecycleEvent::Update,
                &account.uri,
                false,
            )
            .await?;
    }
    Ok(())
}

async fn remove_profiles(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    redis: Option<&ConnectionManager>,
    options: &RemoveOptions,
    before: DateTime<Utc>,
) -> Result<RemoveSummary, Error> {
    let rows = profile_rows(pool, before).await?;
    let concurrency =
        usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let visited = rows.len();
    let results = stream::iter(rows.into_iter().map(|account| {
        let pool = pool.clone();
        let paperclip = paperclip.clone();
        let backend = backend.clone();
        let mut redis = redis.cloned();
        async move {
            let id = account.id;
            let outcome = async {
                if options.verbose {
                    eprintln!("Processing {id}");
                }
                if !options.include_follows && has_follow(&pool, id).await? {
                    return Ok::<_, Error>(None);
                }
                let avatar = account
                    .avatar_file_name
                    .as_deref()
                    .is_some_and(|name| !is_blank(name));
                let header = account
                    .header_file_name
                    .as_deref()
                    .is_some_and(|name| !is_blank(name));
                if !avatar && !header || options.remove_headers && !header {
                    return Ok(None);
                }
                let bytes = i64::from(account.header_file_size.unwrap_or(0))
                    + if options.prune_profiles {
                        i64::from(account.avatar_file_size.unwrap_or(0))
                    } else {
                        0
                    };
                if !options.dry_run {
                    prune_profile(
                        &pool,
                        &paperclip,
                        &backend,
                        &account,
                        options.prune_profiles,
                        redis.as_mut(),
                    )
                    .await?;
                }
                Ok(Some(bytes))
            }
            .await;
            (id, outcome)
        }
    }))
    .buffer_unordered(concurrency)
    .collect::<Vec<_>>()
    .await;
    let mut summary = RemoveSummary {
        visited,
        profile_mode: true,
        ..RemoveSummary::default()
    };
    for (id, result) in results {
        match result {
            Ok(Some(bytes)) => {
                summary.removed += 1;
                summary.bytes += bytes;
            }
            Ok(None) => {}
            Err(error) => summary.errors.push((id, error.to_string())),
        }
    }
    Ok(summary)
}

fn interaction_predicate() -> &'static str {
    "AND NOT EXISTS (SELECT 1 FROM favourites JOIN accounts ON accounts.id=favourites.account_id \
       WHERE favourites.status_id=media_attachments.status_id AND accounts.domain IS NULL) \
     AND NOT EXISTS (SELECT 1 FROM bookmarks WHERE bookmarks.status_id=media_attachments.status_id) \
     AND NOT EXISTS (SELECT 1 FROM statuses WHERE statuses.in_reply_to_id=media_attachments.status_id \
       AND (statuses.uri IS NULL OR statuses.local)) \
     AND NOT EXISTS (SELECT 1 FROM statuses WHERE statuses.reblog_of_id=media_attachments.status_id \
       AND (statuses.uri IS NULL OR statuses.local)) \
     AND NOT EXISTS (SELECT 1 FROM quotes JOIN statuses ON statuses.id=quotes.status_id \
       WHERE quotes.quoted_status_id=media_attachments.status_id AND (statuses.uri IS NULL OR statuses.local)) \
     AND NOT EXISTS (SELECT 1 FROM quotes JOIN statuses ON statuses.id=quotes.quoted_status_id \
       WHERE quotes.status_id=media_attachments.status_id AND (statuses.uri IS NULL OR statuses.local))"
}

async fn media_rows(
    pool: &PgPool,
    before: DateTime<Utc>,
    keep_interacted: bool,
) -> Result<Vec<MediaAttachmentRow>, sqlx::Error> {
    let interaction = if keep_interacted {
        interaction_predicate()
    } else {
        ""
    };
    sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {MEDIA_COLUMNS} FROM media_attachments WHERE remote_url <> '' \
         AND file_file_name IS NOT NULL AND created_at <= $1 {interaction} ORDER BY id"
    )))
    .bind(before.naive_utc())
    .fetch_all(pool)
    .await
}

async fn clear_media(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    row: &MediaAttachmentRow,
    redis: Option<&mut ConnectionManager>,
) -> Result<(), Error> {
    crate::support::paperclip::write::destroy(&row.file_attachment(), paperclip, backend).await?;
    sqlx::query(
        "UPDATE media_attachments SET file_content_type=NULL,file_file_name=NULL,file_file_size=NULL,
         file_updated_at=NULL,updated_at=(now() AT TIME ZONE 'UTC') \
         WHERE id=$1",
    )
    .bind(row.id)
    .execute(pool)
    .await?;
    if let (Some(redis), Some(status_id)) = (redis, row.status_id) {
        crate::config::cache::delete(redis, &format!("v3:statuses/{status_id}")).await?;
    }
    crate::support::paperclip::write::destroy(&row.thumbnail_attachment(), paperclip, backend)
        .await?;
    sqlx::query(
        "UPDATE media_attachments SET thumbnail_content_type=NULL,thumbnail_file_name=NULL,
         thumbnail_file_size=NULL,thumbnail_updated_at=NULL,updated_at=(now() AT TIME ZONE 'UTC') \
         WHERE id=$1",
    )
    .bind(row.id)
    .execute(pool)
    .await?;
    Ok(())
}

async fn remove_attachments(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    redis: Option<&ConnectionManager>,
    options: &RemoveOptions,
    before: DateTime<Utc>,
) -> Result<RemoveSummary, Error> {
    let rows = media_rows(pool, before, options.keep_interacted).await?;
    let concurrency =
        usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let visited = rows.len();
    let results = stream::iter(rows.into_iter().map(|row| {
        let pool = pool.clone();
        let paperclip = paperclip.clone();
        let backend = backend.clone();
        let mut redis = redis.cloned();
        async move {
            let id = row.id;
            let outcome = async {
                if options.verbose {
                    eprintln!("Processing {id}");
                }
                let Some(file_name) = row.file_file_name.as_deref() else {
                    return Ok::<_, Error>(None);
                };
                if is_blank(file_name) {
                    return Ok(None);
                }
                let bytes = i64::from(row.file_file_size.unwrap_or(0))
                    + i64::from(row.thumbnail_file_size.unwrap_or(0));
                if !options.dry_run {
                    clear_media(&pool, &paperclip, &backend, &row, redis.as_mut()).await?;
                }
                Ok(Some(bytes))
            }
            .await;
            (id, outcome)
        }
    }))
    .buffer_unordered(concurrency)
    .collect::<Vec<_>>()
    .await;
    let mut summary = RemoveSummary {
        visited,
        profile_mode: false,
        ..RemoveSummary::default()
    };
    for (id, result) in results {
        match result {
            Ok(Some(bytes)) => {
                summary.removed += 1;
                summary.bytes += bytes;
            }
            Ok(None) => {}
            Err(error) => summary.errors.push((id, error.to_string())),
        }
    }
    Ok(summary)
}

pub async fn remove(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    redis: Option<&ConnectionManager>,
    options: &RemoveOptions,
    now: DateTime<Utc>,
) -> Result<RemoveSummary, Error> {
    validate_remove(options)?;
    let before = cutoff(options.days, now)?;
    if options.prune_profiles || options.remove_headers {
        remove_profiles(pool, paperclip, backend, redis, options, before).await
    } else {
        remove_attachments(pool, paperclip, backend, redis, options, before).await
    }
}

fn human_size(bytes: i64) -> String {
    crate::vendor::number_helper::number_to_human_size_for_locale(bytes, "en")
        .unwrap_or_else(|| "0 Bytes".to_owned())
}

pub fn remove_output(summary: &RemoveSummary, dry_run: bool) -> String {
    let suffix = if dry_run { " (DRY RUN)" } else { "" };
    if summary.profile_mode {
        format!(
            "Visited {} accounts and removed profile media totaling {}{suffix}\n",
            summary.visited,
            human_size(summary.bytes)
        )
    } else {
        format!(
            "Removed {} media attachments (approx. {}){suffix}\n",
            summary.removed,
            human_size(summary.bytes)
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, clap::Args)]
pub struct OrphanOptions {
    #[arg(long)]
    pub start_after: Option<String>,
    #[arg(long)]
    pub prefix: Option<String>,
    #[arg(long)]
    pub fix_permissions: bool,
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrphanSummary {
    pub removed: usize,
    pub bytes: i64,
    pub messages: Vec<String>,
}

enum FileState {
    Valid,
    Orphan,
    Unrecognized,
}

fn attachment_variant(attachment: &Attachment, file_name: &str) -> bool {
    let Some(original) = attachment.original_filename.as_deref() else {
        return false;
    };
    if original == file_name {
        return true;
    }
    let formats = attachment
        .styles
        .values()
        .filter_map(|style| style.format.as_deref())
        .collect::<HashSet<_>>();
    if formats.is_empty() {
        return false;
    }
    let other = Path::new(file_name);
    let original = Path::new(original);
    let Some(extension) = other.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    formats.contains(extension)
        && other.file_stem().and_then(|value| value.to_str())
            == original.file_stem().and_then(|value| value.to_str())
}

fn recognized_segments(key: &str) -> Option<Vec<&str>> {
    let segments = key
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty() && *segment != "cache")
        .collect::<Vec<_>>();
    for size in [10usize, 7] {
        if segments.len() < size {
            continue;
        }
        let candidate = &segments[segments.len() - size..];
        if matches!(
            candidate[0],
            "accounts"
                | "backups"
                | "custom_emojis"
                | "media_attachments"
                | "preview_cards"
                | "preview_card_providers"
                | "site_uploads"
        ) {
            return Some(candidate.to_vec());
        }
    }
    None
}

fn attachment_name(segment: &str) -> Option<&'static str> {
    match segment {
        "avatars" => Some("avatar"),
        "headers" => Some("header"),
        "dumps" => Some("dump"),
        "images" => Some("image"),
        "files" => Some("file"),
        "thumbnails" => Some("thumbnail"),
        "icons" => Some("icon"),
        _ => None,
    }
}

async fn attachment_for(
    pool: &PgPool,
    class: &str,
    name: &str,
    id: i64,
) -> Result<Option<Attachment>, Error> {
    Ok(match (class, name) {
        ("accounts", "avatar" | "header") => sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(
            format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id=$1"),
        ))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .map(|row| {
            if name == "avatar" {
                row.avatar_attachment()
            } else {
                row.header_attachment()
            }
        }),
        ("backups", "dump") => {
            sqlx::query_as::<_, crate::models::backup::Backup>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM backups WHERE id=$1",
                crate::models::backup::COLUMNS
            )))
            .bind(id)
            .fetch_optional(pool)
            .await?
            .map(|row| row.dump_attachment())
        }
        ("custom_emojis", "image") => sqlx::query_as::<
            _,
            crate::models::custom_emoji::CustomEmojiRow,
        >(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM custom_emojis WHERE id=$1",
            crate::models::custom_emoji::COLUMNS
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .map(|row| row.image_attachment()),
        ("media_attachments", "file" | "thumbnail") => {
            MediaAttachmentRow::find_by_id(pool, id).await?.map(|row| {
                if name == "file" {
                    row.file_attachment()
                } else {
                    row.thumbnail_attachment()
                }
            })
        }
        ("preview_cards", "image") => {
            sqlx::query_as::<_, crate::models::preview_card::PreviewCard>(sqlx::AssertSqlSafe(
                format!(
                    "SELECT {} FROM preview_cards WHERE id=$1",
                    crate::models::preview_card::CARD_COLUMNS
                ),
            ))
            .bind(id)
            .fetch_optional(pool)
            .await?
            .map(|row| row.image_attachment())
        }
        ("preview_card_providers", "icon") => sqlx::query_as::<
            _,
            crate::models::preview_card_provider::PreviewCardProvider,
        >(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM preview_card_providers WHERE id=$1",
            crate::models::preview_card_provider::COLUMNS
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .map(|row| row.icon_attachment()),
        ("site_uploads", "file") => sqlx::query_as::<_, crate::models::site_upload::SiteUpload>(
            sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM site_uploads WHERE id=$1",
                crate::models::site_upload::COLUMNS
            )),
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .map(|row| row.file_attachment()),
        _ => return Ok(None),
    })
}

async fn file_state(pool: &PgPool, key: &str) -> Result<FileState, Error> {
    let Some(segments) = recognized_segments(key) else {
        return Ok(FileState::Unrecognized);
    };
    let Some(name) = attachment_name(segments[1]) else {
        return Ok(FileState::Unrecognized);
    };
    if !matches!(
        (segments[0], name),
        ("accounts", "avatar" | "header")
            | ("backups", "dump")
            | ("custom_emojis", "image")
            | ("media_attachments", "file" | "thumbnail")
            | ("preview_cards", "image")
            | ("preview_card_providers", "icon")
            | ("site_uploads", "file")
    ) {
        return Ok(FileState::Unrecognized);
    }
    let id = segments[2..segments.len() - 2]
        .join("")
        .parse::<i64>()
        .unwrap_or(0);
    let Some(attachment) = attachment_for(pool, segments[0], name, id).await? else {
        return Ok(FileState::Orphan);
    };
    Ok(
        if attachment_variant(&attachment, segments[segments.len() - 1]) {
            FileState::Valid
        } else {
            FileState::Orphan
        },
    )
}

fn filesystem_root(paperclip: &PaperclipOptions) -> PathBuf {
    let raw = paperclip
        .path
        .split(":prefix_path")
        .next()
        .unwrap_or(&paperclip.path)
        .trim_end_matches(['/', '\\'])
        .replace(":rails_root", &paperclip.rails_root);
    PathBuf::from(raw)
}

fn prefixed_root(root: &Path, prefix: Option<&str>) -> Result<PathBuf, Error> {
    let mut result = root.to_path_buf();
    if let Some(prefix) = prefix.filter(|prefix| !prefix.is_empty()) {
        for component in Path::new(prefix).components() {
            match component {
                Component::Normal(value) => result.push(value),
                Component::CurDir => {}
                Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                    return Err(Error::InvalidPrefix);
                }
            }
        }
    }
    Ok(result)
}

fn filesystem_files(root: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(path) = pending.pop() {
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if metadata.is_dir() {
            for entry in std::fs::read_dir(path)? {
                pending.push(entry?.path());
            }
        } else {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

async fn remove_filesystem_orphans(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    options: &OrphanOptions,
    summary: &mut OrphanSummary,
) -> Result<(), Error> {
    let root = filesystem_root(paperclip);
    let start = prefixed_root(&root, options.prefix.as_deref())?;
    for path in detached(move || filesystem_files(&start)).await? {
        let key = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .trim_start_matches(['/', '\\'])
            .replace('\\', "/");
        match file_state(pool, &key).await? {
            FileState::Valid => {}
            FileState::Unrecognized => summary
                .messages
                .push(format!("Unrecognized file found: {}", path.display())),
            FileState::Orphan => {
                let (orphan, root, dry_run) = (path.clone(), root.clone(), options.dry_run);
                let outcome = detached(move || {
                    let size = std::fs::metadata(&orphan)?.len() as i64;
                    if !dry_run {
                        std::fs::remove_file(&orphan)?;
                        let mut parent = orphan.parent().map(Path::to_path_buf);
                        while let Some(directory) = parent {
                            if directory == root {
                                break;
                            }
                            match std::fs::remove_dir(&directory) {
                                Ok(()) => parent = directory.parent().map(Path::to_path_buf),
                                Err(error)
                                    if error.kind() == std::io::ErrorKind::DirectoryNotEmpty =>
                                {
                                    break;
                                }
                                Err(error) => return Err(error),
                            }
                        }
                    }
                    Ok::<_, std::io::Error>(size)
                })
                .await;
                match outcome {
                    Ok(size) => {
                        summary.removed += 1;
                        summary.bytes += size;
                        summary
                            .messages
                            .push(format!("Found and removed orphan: {key}"));
                    }
                    Err(error) => summary
                        .messages
                        .push(format!("Error processing {}: {error}", path.display())),
                }
            }
        }
    }
    Ok(())
}

async fn remove_s3_orphans(
    pool: &PgPool,
    store: &crate::support::paperclip::storage::s3::Store,
    options: &OrphanOptions,
    summary: &mut OrphanSummary,
) -> Result<(), Error> {
    let mut last_key = options.start_after.clone();
    loop {
        let listing = {
            let (store, start_after, prefix) =
                (store.clone(), last_key.clone(), options.prefix.clone());
            detached(move || {
                store.list_objects(
                    start_after.as_deref(),
                    prefix.as_deref(),
                    BATCH_SIZE as usize,
                )
            })
            .await
        };
        let objects = match listing {
            Ok(objects) => objects,
            Err(error) => {
                summary
                    .messages
                    .push(format!("Error fetching list of files: {error}"));
                if let Some(last_key) = &last_key {
                    summary.messages.push(format!(
                        "If you want to continue from this point, add --start-after={last_key} to your command"
                    ));
                }
                break;
            }
        };
        if objects.is_empty() {
            break;
        }
        let next_key = objects[objects.len() - 1].key.clone();
        if last_key.as_deref() == Some(next_key.as_str()) {
            summary
                .messages
                .push("Error fetching list of files: object listing did not advance".to_owned());
            break;
        }
        last_key = Some(next_key);
        for object in objects {
            if options.fix_permissions && !options.dry_run {
                if let Some(acl) = store.acl.clone() {
                    let (store, key) = (store.clone(), object.key.clone());
                    detached(move || store.put_acl(&key, &acl)).await?;
                }
            }
            match file_state(pool, &object.key).await? {
                FileState::Valid => {}
                FileState::Unrecognized => summary
                    .messages
                    .push(format!("Unrecognized file found: {}", object.key)),
                FileState::Orphan => match if options.dry_run {
                    Ok(())
                } else {
                    let (store, key) = (store.clone(), object.key.clone());
                    detached(move || store.delete(&key)).await
                } {
                    Ok(()) => {
                        summary.removed += 1;
                        summary.bytes += object.size;
                        summary
                            .messages
                            .push(format!("Found and removed orphan: {}", object.key));
                    }
                    Err(error) => summary
                        .messages
                        .push(format!("Error processing {}: {error}", object.key)),
                },
            }
        }
    }
    Ok(())
}

pub async fn remove_orphans(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &OrphanOptions,
) -> Result<OrphanSummary, Error> {
    let mut summary = OrphanSummary::default();
    match backend {
        Backend::Filesystem => {
            remove_filesystem_orphans(pool, paperclip, options, &mut summary).await?
        }
        Backend::S3(store) => remove_s3_orphans(pool, store, options, &mut summary).await?,
        Backend::Swift(_) => return Err(Error::FogUnsupported),
        Backend::Azure(_) => return Err(Error::AzureUnsupported),
    }
    Ok(summary)
}

pub fn orphan_output(summary: &OrphanSummary, dry_run: bool) -> String {
    format!(
        "Removed {} orphans (approx. {}){}\n",
        summary.removed,
        human_size(summary.bytes),
        if dry_run { " (DRY RUN)" } else { "" }
    )
}

#[derive(Debug, Clone, PartialEq, clap::Args)]
pub struct RefreshOptions {
    #[arg(long)]
    pub account: Option<String>,
    #[arg(long)]
    pub domain: Option<String>,
    #[arg(long)]
    pub status: Option<i64>,
    #[arg(long, allow_hyphen_values = true)]
    pub days: Option<f64>,
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    pub concurrency: i64,
    #[arg(short = 'v', long)]
    pub verbose: bool,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long)]
    pub force: bool,
}

impl Default for RefreshOptions {
    fn default() -> Self {
        Self {
            account: None,
            domain: None,
            status: None,
            days: None,
            concurrency: 5,
            verbose: false,
            dry_run: false,
            force: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefreshSummary {
    pub visited: usize,
    pub downloaded: usize,
    pub bytes: i64,
    pub errors: Vec<(i64, String)>,
}

impl Error {
    fn no_account() -> Self {
        Self::NoAccount
    }

    fn no_source() -> Self {
        Self::NoRefreshSource
    }
}

async fn refresh_rows(
    pool: &PgPool,
    options: &RefreshOptions,
    now: DateTime<Utc>,
) -> Result<Vec<MediaAttachmentRow>, Error> {
    let columns = MEDIA_COLUMNS
        .split(',')
        .map(|column| format!("media_attachments.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(",");
    let (predicate, bind): (&str, Option<String>) = if let Some(status) = options.status {
        ("media_attachments.status_id = $1", Some(status.to_string()))
    } else if let Some(handle) = &options.account {
        let mut parts = handle.split('@');
        let username = parts.next().unwrap_or_default();
        let domain = parts.next();
        let Some(account) = crate::models::account::find_remote(pool, username, domain).await?
        else {
            return Err(Error::no_account());
        };
        (
            "media_attachments.account_id = $1",
            Some(account.id.to_string()),
        )
    } else if let Some(domain) = &options.domain {
        (
            crate::models::account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE,
            Some(format!("%.{domain}")),
        )
    } else if options.days.is_some() {
        (
            "media_attachments.remote_url <> '' AND $1::text IS NULL",
            None,
        )
    } else {
        return Err(Error::no_source());
    };

    let mut sql = format!(
        "SELECT {columns} FROM media_attachments \
         JOIN accounts ON accounts.id=media_attachments.account_id WHERE {predicate}"
    );
    if options.days.is_some() {
        sql.push_str(" AND media_attachments.id > $2");
    }
    sql.push_str(" ORDER BY media_attachments.id");
    let mut query = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(&*sql));
    if let Some(bind) = bind {
        if predicate.contains("status_id") || predicate.contains("account_id = $1") {
            query = query.bind(bind.parse::<i64>().unwrap_or_default());
        } else {
            query = query.bind(bind);
        }
    } else {
        query = query.bind(Option::<String>::None);
    }
    if let Some(days) = options.days {
        let threshold =
            crate::support::mastodon::snowflake::id_at_seconds(cutoff(days, now)?.timestamp());
        query = query.bind(threshold);
    }
    Ok(query.fetch_all(pool).await?)
}

pub struct Downloader<'a> {
    pub environment: &'a crate::app::lib::request::Environment,
    pub binaries: &'a crate::models::media_attachment::Binaries,
}

pub async fn refresh(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    redis: Option<&ConnectionManager>,
    downloader: &Downloader<'_>,
    options: &RefreshOptions,
    now: DateTime<Utc>,
) -> Result<RefreshSummary, Error> {
    if options.concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    if options.days.is_some_and(|days| !days.is_finite()) {
        return Err(Error::InvalidDays);
    }
    let rows = refresh_rows(pool, options, now).await?;
    let visited = rows.len();
    let concurrency =
        usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let date = crate::app::services::activitypub_context::http_date(now);
    let results = stream::iter(rows.into_iter().map(|mut row| {
        let pool = pool.clone();
        let paperclip = paperclip.clone();
        let backend = backend.clone();
        let mut redis = redis.cloned();
        let environment = downloader.environment.clone();
        let binaries = downloader.binaries.clone();
        let date = date.clone();
        async move {
            let id = row.id;
            let outcome = async {
                if options.verbose {
                    eprintln!("Processing {id}");
                }
                if is_blank(&row.remote_url)
                    || !options.force
                        && row
                            .file_file_name
                            .as_deref()
                            .is_some_and(|name| !is_blank(name))
                {
                    return Ok::<_, Error>(None);
                }
                let domain: Option<String> =
                    sqlx::query_scalar("SELECT domain FROM accounts WHERE id=$1")
                        .bind(row.account_id)
                        .fetch_optional(&pool)
                        .await?
                        .flatten();
                if crate::models::domain_block::rejects_media_db(&pool, domain.as_deref()).await? {
                    return Ok(None);
                }
                if !options.dry_run {
                    let storage = Storage {
                        options: &paperclip,
                        store: &backend,
                    };
                    if let Err(error) = row
                        .download_file(
                            &pool,
                            &storage,
                            crate::models::concerns::remotable::Fetch {
                                date: &date,
                                environment: &environment,
                                signer: None,
                            },
                            &binaries,
                        )
                        .await?
                    {
                        return Err(Error::Application(crate::error::AppError::Internal(
                            error.to_string(),
                        )));
                    }
                    if let (Some(redis), Some(status_id)) = (redis.as_mut(), row.status_id) {
                        crate::config::cache::delete(redis, &format!("v3:statuses/{status_id}"))
                            .await?;
                    }
                    row.download_thumbnail(
                        &pool,
                        &storage,
                        crate::models::concerns::remotable::Fetch {
                            date: &date,
                            environment: &environment,
                            signer: None,
                        },
                        &binaries,
                    )
                    .await?;
                }
                Ok(Some(
                    i64::from(row.file_file_size.unwrap_or(0))
                        + i64::from(row.thumbnail_file_size.unwrap_or(0)),
                ))
            }
            .await;
            (id, outcome)
        }
    }))
    .buffer_unordered(concurrency)
    .collect::<Vec<_>>()
    .await;
    let mut summary = RefreshSummary {
        visited,
        ..RefreshSummary::default()
    };
    for (id, outcome) in results {
        match outcome {
            Ok(Some(bytes)) => {
                summary.downloaded += 1;
                summary.bytes += bytes;
            }
            Ok(None) => {}
            Err(error) => summary.errors.push((id, error.to_string())),
        }
    }
    Ok(summary)
}

pub fn refresh_output(summary: &RefreshSummary, dry_run: bool) -> String {
    format!(
        "Downloaded {} media attachments (approx. {}){}\n",
        summary.downloaded,
        human_size(summary.bytes),
        if dry_run { " (DRY RUN)" } else { "" }
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageRow {
    pub label: &'static str,
    pub total: i64,
    pub local: Option<i64>,
}

async fn sum(pool: &PgPool, sql: &str) -> Result<i64, sqlx::Error> {
    Ok(
        sqlx::query_scalar::<_, Option<i64>>(sqlx::AssertSqlSafe(sql))
            .fetch_one(pool)
            .await?
            .unwrap_or(0),
    )
}

pub async fn usage(pool: &PgPool) -> Result<Vec<UsageRow>, Error> {
    let attachments = sum(
        pool,
        "SELECT SUM(COALESCE(file_file_size,0)::bigint + COALESCE(thumbnail_file_size,0)::bigint)::bigint FROM media_attachments",
    )
    .await?;
    let local_attachments = sum(
        pool,
        "SELECT SUM(COALESCE(media_attachments.file_file_size,0)::bigint + \
         COALESCE(media_attachments.thumbnail_file_size,0)::bigint)::bigint FROM media_attachments \
         JOIN accounts ON accounts.id=media_attachments.account_id WHERE accounts.domain IS NULL",
    )
    .await?;
    let emoji = sum(
        pool,
        "SELECT SUM(image_file_size::bigint)::bigint FROM custom_emojis",
    )
    .await?;
    let local_emoji = sum(
        pool,
        "SELECT SUM(image_file_size::bigint)::bigint FROM custom_emojis WHERE domain IS NULL",
    )
    .await?;
    let avatars = sum(
        pool,
        "SELECT SUM(avatar_file_size::bigint)::bigint FROM accounts",
    )
    .await?;
    let local_avatars = sum(
        pool,
        "SELECT SUM(avatar_file_size::bigint)::bigint FROM accounts WHERE domain IS NULL",
    )
    .await?;
    let headers = sum(
        pool,
        "SELECT SUM(header_file_size::bigint)::bigint FROM accounts",
    )
    .await?;
    let local_headers = sum(
        pool,
        "SELECT SUM(header_file_size::bigint)::bigint FROM accounts WHERE domain IS NULL",
    )
    .await?;
    Ok(vec![
        UsageRow {
            label: "Attachments",
            total: attachments,
            local: Some(local_attachments).filter(|value| *value != 0),
        },
        UsageRow {
            label: "Custom Emoji",
            total: emoji,
            local: Some(local_emoji).filter(|value| *value != 0),
        },
        UsageRow {
            label: "Avatars",
            total: avatars,
            local: Some(local_avatars).filter(|value| *value != 0),
        },
        UsageRow {
            label: "Headers",
            total: headers,
            local: Some(local_headers).filter(|value| *value != 0),
        },
        UsageRow {
            label: "Preview Cards",
            total: sum(
                pool,
                "SELECT SUM(image_file_size::bigint)::bigint FROM preview_cards",
            )
            .await?,
            local: None,
        },
        UsageRow {
            label: "Backups",
            total: sum(pool, "SELECT SUM(dump_file_size)::bigint FROM backups").await?,
            local: None,
        },
        UsageRow {
            label: "Settings",
            total: sum(
                pool,
                "SELECT SUM(file_file_size::bigint)::bigint FROM site_uploads",
            )
            .await?,
            local: None,
        },
    ])
}

pub fn usage_output(rows: &[UsageRow]) -> String {
    let mut table = vec![("Object".to_owned(), "Total".to_owned(), "Local".to_owned())];
    table.extend(rows.iter().map(|row| {
        (
            row.label.to_owned(),
            human_size(row.total),
            row.local.map(human_size).unwrap_or_default(),
        )
    }));
    let first = table.iter().map(|row| row.0.len()).max().unwrap_or(0);
    let second = table.iter().map(|row| row.1.len()).max().unwrap_or(0);
    let mut output = String::new();
    for (object, total, local) in table {
        output.push_str(&format!(
            "{object:first$}  {total:second$}  {local}\n",
            first = first,
            second = second
        ));
    }
    output
}

fn class_name(segment: &str) -> Option<&'static str> {
    match segment {
        "accounts" => Some("Account"),
        "backups" => Some("Backup"),
        "custom_emojis" => Some("CustomEmoji"),
        "media_attachments" => Some("MediaAttachment"),
        "preview_cards" => Some("PreviewCard"),
        "preview_card_providers" => Some("PreviewCardProvider"),
        "site_uploads" => Some("SiteUpload"),
        _ => None,
    }
}

pub async fn lookup(
    pool: &PgPool,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    url: &str,
) -> Result<String, Error> {
    let parsed =
        crate::vendor::addressable_uri::Uri::parse_str(url).map_err(|_| Error::InvalidUrl)?;
    let Some(segments) = recognized_segments(parsed.path()) else {
        return Err(Error::NotMediaUrl);
    };
    let Some(model) = class_name(segments[0]) else {
        return Err(Error::UnknownModel(segments[0].to_owned()));
    };
    let id = segments[2..segments.len() - 2]
        .join("")
        .parse::<i64>()
        .unwrap_or(0);
    let target = match model {
        "Account" => {
            let Some(account) = crate::models::account::find_by_id(pool, id).await? else {
                return Err(Error::MissingRecord);
            };
            Some(crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(&account),
            ))
        }
        "MediaAttachment" => {
            let Some(media) = MediaAttachmentRow::find_by_id(pool, id).await? else {
                return Err(Error::MissingRecord);
            };
            let Some(status_id) = media.status_id else {
                return Err(Error::MissingRecord);
            };
            let Some(status) =
                crate::models::status::StatusRow::find_by_id(pool, status_id).await?
            else {
                return Err(Error::MissingRecord);
            };
            let Some(account) = crate::models::account::find_by_id(pool, status.account_id).await?
            else {
                return Err(Error::MissingRecord);
            };
            Some(crate::app::lib::activitypub_tag_manager::Target::Status(
                crate::app::lib::inline_renderer::status_ref(&status, &account, None),
            ))
        }
        "Backup" => {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM backups WHERE id=$1)")
                .bind(id)
                .fetch_one(pool)
                .await?
                .then_some(None)
                .ok_or(Error::MissingRecord)?
        }
        "CustomEmoji" => {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM custom_emojis WHERE id=$1)")
                .bind(id)
                .fetch_one(pool)
                .await?
                .then_some(None)
                .ok_or(Error::MissingRecord)?
        }
        "PreviewCard" => {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM preview_cards WHERE id=$1)")
                .bind(id)
                .fetch_one(pool)
                .await?
                .then_some(None)
                .ok_or(Error::MissingRecord)?
        }
        "PreviewCardProvider" => sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM preview_card_providers WHERE id=$1)",
        )
        .bind(id)
        .fetch_one(pool)
        .await?
        .then_some(None)
        .ok_or(Error::MissingRecord)?,
        "SiteUpload" => {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM site_uploads WHERE id=$1)")
                .bind(id)
                .fetch_one(pool)
                .await?
                .then_some(None)
                .ok_or(Error::MissingRecord)?
        }
        _ => return Err(Error::UnknownModel(model.to_owned())),
    };
    let Some(target) = target else {
        return Err(Error::NoPublicUrl);
    };
    renderer
        .ctx
        .uris
        .url_for(&target)
        .filter(|url| !url.is_empty())
        .ok_or(Error::NoPublicUrl)
}
