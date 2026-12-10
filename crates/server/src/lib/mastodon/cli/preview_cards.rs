use chrono::{DateTime, TimeDelta, Utc};
use futures_util::{stream, StreamExt};
use sqlx::PgPool;

use crate::models::concerns::attachmentable::Storage;
use crate::models::preview_card::{PreviewCard, Type, CARD_COLUMNS};
use crate::support::paperclip::attachment::Options as PaperclipOptions;
use crate::support::paperclip::storage::Backend;
use crate::vendor::number_helper::number_to_human_size_for_locale;

const BATCH_SIZE: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, clap::Args)]
pub struct Options {
    #[arg(long, default_value_t = 180.0, allow_hyphen_values = true)]
    pub days: f64,
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    pub concurrency: i64,
    #[arg(short = 'v', long)]
    pub verbose: bool,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long)]
    pub link: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            days: 180.0,
            concurrency: 5,
            verbose: false,
            dry_run: false,
            link: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub processed: usize,
    pub bytes: i64,
    pub errors: Vec<(i64, String)>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot run with this concurrency setting, must be at least 1")]
    InvalidConcurrency,
    #[error("invalid number of days")]
    InvalidDays,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

pub fn validate(options: &Options) -> Result<(), Error> {
    if options.concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    if !options.days.is_finite() {
        return Err(Error::InvalidDays);
    }
    Ok(())
}

pub fn cutoff(options: &Options, now: DateTime<Utc>) -> Result<DateTime<Utc>, Error> {
    validate(options)?;
    let milliseconds = options.days * 86_400_000.0;
    if milliseconds < i64::MIN as f64 || milliseconds > i64::MAX as f64 {
        return Err(Error::InvalidDays);
    }
    now.checked_sub_signed(TimeDelta::milliseconds(milliseconds as i64))
        .ok_or(Error::InvalidDays)
}

async fn batch(
    pool: &PgPool,
    updated_before: DateTime<Utc>,
    link: bool,
    after_id: i64,
) -> Result<Vec<PreviewCard>, sqlx::Error> {
    sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
        "SELECT {CARD_COLUMNS} FROM preview_cards \
         WHERE image_file_name IS NOT NULL AND image_file_name <> '' \
           AND updated_at < $1 AND ($2 = FALSE OR type = $3) AND id > $4 \
         ORDER BY id LIMIT $5"
    )))
    .bind(updated_before.naive_utc())
    .bind(link)
    .bind(Type::Link.as_i32())
    .bind(after_id)
    .bind(BATCH_SIZE)
    .fetch_all(pool)
    .await
}

pub async fn remove(
    pool: &PgPool,
    paperclip: &PaperclipOptions,
    backend: &Backend,
    options: &Options,
    now: DateTime<Utc>,
) -> Result<Summary, Error> {
    let updated_before = cutoff(options, now)?;
    let concurrency =
        usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let mut summary = Summary::default();
    let mut after_id = 0;

    loop {
        let cards = batch(pool, updated_before, options.link, after_id).await?;
        if cards.is_empty() {
            break;
        }
        after_id = cards[cards.len() - 1].id;
        summary.processed += cards.len();
        let results = stream::iter(cards.into_iter().map(|card| {
            let pool = pool.clone();
            let paperclip = paperclip.clone();
            let backend = backend.clone();
            async move {
                if options.verbose {
                    eprintln!("Processing {}", card.id);
                }
                let size = card.image_file_size.map(i64::from);
                if options.dry_run {
                    return (card.id, size, None);
                }
                let storage = Storage {
                    options: &paperclip,
                    store: &backend,
                };
                match card.clear_image(&pool, &storage).await {
                    Ok(_) => (card.id, size, None),
                    Err(error) => (card.id, None, Some(error.to_string())),
                }
            }
        }))
        .buffer_unordered(concurrency)
        .collect::<Vec<_>>()
        .await;

        for (id, size, error) in results {
            if let Some(size) = size {
                summary.bytes += size;
            }
            if let Some(error) = error {
                eprintln!("Error processing {id}: {error}");
                summary.errors.push((id, error));
            }
        }

        if summary.processed % BATCH_SIZE as usize != 0 {
            break;
        }
    }

    Ok(summary)
}

pub fn message(summary: &Summary, options: &Options) -> String {
    let link = if options.link { "link-type " } else { "" };
    let size = number_to_human_size_for_locale(summary.bytes, "en").unwrap_or_default();
    let dry_run = if options.dry_run { " (DRY RUN)" } else { "" };
    format!(
        "Removed media from {} {link}preview cards (approx. {size}){dry_run}",
        summary.processed
    )
}
