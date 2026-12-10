use std::time::Instant;

use chrono::{DateTime, TimeDelta, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::{MediaAttachmentRow, COLUMNS as MEDIA_COLUMNS};

#[derive(Debug, Clone, Copy, PartialEq, clap::Args)]
pub struct Options {
    #[arg(long, default_value_t = 90.0, allow_hyphen_values = true)]
    pub days: f64,
    #[arg(short = 'b', long, default_value_t = 1_000, allow_hyphen_values = true)]
    pub batch_size: i64,
    #[arg(long = "continue")]
    pub continue_previous: bool,
    #[arg(long)]
    pub clean_followed: bool,
    #[arg(long)]
    pub skip_status_remove: bool,
    #[arg(long)]
    pub skip_media_remove: bool,
    #[arg(long)]
    pub compress_database: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            days: 90.0,
            batch_size: 1_000,
            continue_previous: false,
            clean_followed: false,
            skip_status_remove: false,
            skip_media_remove: false,
            compress_database: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub statuses_processed: usize,
    pub statuses_removed: u64,
    pub media_processed: usize,
    pub media_removed: usize,
    pub conversations_processed: usize,
    pub conversations_removed: u64,
    pub messages: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot run with this batch_size setting, must be at least 1")]
    InvalidBatchSize,
    #[error("invalid number of days")]
    InvalidDays,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
}

pub fn validate(options: &Options) -> Result<(), Error> {
    if options.batch_size < 1 {
        return Err(Error::InvalidBatchSize);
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

async fn table_exists(pool: &PgPool, table: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(table)
        .fetch_one(pool)
        .await
}

async fn reset_id_table(pool: &PgPool, table: &str) -> Result<(), sqlx::Error> {
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
        .execute(pool)
        .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TABLE {table} (id bigint PRIMARY KEY)"
    )))
    .execute(pool)
    .await?;
    Ok(())
}

async fn id_batch(
    pool: &PgPool,
    table: &str,
    after_id: i64,
    batch_size: i64,
) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} WHERE id > $1 ORDER BY id LIMIT $2"
    )))
    .bind(after_id)
    .bind(batch_size)
    .fetch_all(pool)
    .await
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    options: &'a Options,
    now: DateTime<Utc>,
    minimum_id: i64,
}

async fn remove_statuses(
    pool: &PgPool,
    scope: &Scope<'_>,
    summary: &mut Summary,
) -> Result<(), Error> {
    let Scope {
        options,
        now,
        minimum_id,
    } = *scope;
    if options.skip_status_remove {
        return Ok(());
    }
    let started = Instant::now();
    let max_id =
        crate::support::mastodon::snowflake::id_at_seconds(cutoff(options.days, now)?.timestamp());
    let continuing =
        options.continue_previous && table_exists(pool, "statuses_to_be_deleted").await?;
    if !continuing {
        summary.messages.push(
            "Extract the deletion target from statuses... This might take a while...".to_owned(),
        );
        reset_id_table(pool, "statuses_to_be_deleted").await?;
        sqlx::query(
            "INSERT INTO statuses_to_be_deleted (id) \
             SELECT statuses.id FROM statuses WHERE deleted_at IS NULL AND NOT local AND uri IS NOT NULL AND id < $1 \
             AND NOT EXISTS (SELECT 1 FROM statuses AS statuses1 WHERE statuses.id = statuses1.in_reply_to_id) \
             AND NOT EXISTS (SELECT 1 FROM statuses AS statuses1 WHERE statuses1.id = statuses.reblog_of_id AND (statuses1.uri IS NULL OR statuses1.local)) \
             AND NOT EXISTS (SELECT 1 FROM statuses AS statuses1 WHERE statuses.id = statuses1.reblog_of_id AND (statuses1.uri IS NULL OR statuses1.local OR statuses1.id >= $1)) \
             AND NOT EXISTS (SELECT 1 FROM status_pins WHERE statuses.id = status_id) \
             AND NOT EXISTS (SELECT 1 FROM mentions WHERE statuses.id = mentions.status_id AND mentions.account_id IN (SELECT accounts.id FROM accounts WHERE domain IS NULL)) \
             AND NOT EXISTS (SELECT 1 FROM favourites WHERE statuses.id = favourites.status_id AND favourites.account_id IN (SELECT accounts.id FROM accounts WHERE domain IS NULL)) \
             AND NOT EXISTS (SELECT 1 FROM bookmarks WHERE statuses.id = bookmarks.status_id AND bookmarks.account_id IN (SELECT accounts.id FROM accounts WHERE domain IS NULL)) \
             AND NOT EXISTS (SELECT 1 FROM quotes JOIN statuses statuses1 ON quotes.status_id = statuses1.id WHERE quotes.quoted_status_id = statuses.id AND (statuses1.uri IS NULL OR statuses1.local)) \
             AND NOT EXISTS (SELECT 1 FROM quotes JOIN statuses statuses1 ON quotes.quoted_status_id = statuses1.id WHERE quotes.status_id = statuses.id AND (statuses1.uri IS NULL OR statuses1.local)) \
             AND ($2 OR NOT EXISTS (SELECT 1 FROM follows WHERE statuses.account_id = follows.target_account_id)) \
             AND statuses.id > $3",
        )
        .bind(max_id)
        .bind(options.clean_followed)
        .bind(minimum_id)
        .execute(pool)
        .await?;
        summary
            .messages
            .push("Removing temporary database indices to restore write performance...".to_owned());
    }
    summary
        .messages
        .push("Beginning statuses removal... This might take a while...".to_owned());
    let mut after_id = minimum_id;
    loop {
        let ids = id_batch(pool, "statuses_to_be_deleted", after_id, options.batch_size).await?;
        if ids.is_empty() {
            break;
        }
        after_id = ids[ids.len() - 1];
        summary.statuses_processed += ids.len();
        summary.statuses_removed += sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
            .bind(&ids)
            .execute(pool)
            .await?
            .rows_affected();
    }
    sqlx::query("DROP TABLE statuses_to_be_deleted")
        .execute(pool)
        .await?;
    summary.messages.push(format!(
        "Done after {}s, removed {} out of {} statuses.",
        started.elapsed().as_secs_f64(),
        summary.statuses_removed,
        summary.statuses_processed
    ));
    Ok(())
}

async fn analyze(
    pool: &PgPool,
    table: &str,
    compress: bool,
    summary: &mut Summary,
) -> Result<(), Error> {
    if compress {
        summary
            .messages
            .push(format!("Running \"VACUUM FULL ANALYZE {table}\"..."));
        sqlx::query(sqlx::AssertSqlSafe(format!("VACUUM FULL ANALYZE {table}")))
            .execute(pool)
            .await?;
        summary
            .messages
            .push(format!("Running \"REINDEX TABLE {table}\"..."));
        sqlx::query(sqlx::AssertSqlSafe(format!("REINDEX TABLE {table}")))
            .execute(pool)
            .await?;
    } else {
        summary
            .messages
            .push(format!("Running \"ANALYZE {table}\"..."));
        sqlx::query(sqlx::AssertSqlSafe(format!("ANALYZE {table}")))
            .execute(pool)
            .await?;
    }
    Ok(())
}

async fn remove_media(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    cache_buster_enabled: bool,
    scope: &Scope<'_>,
    summary: &mut Summary,
) -> Result<(), Error> {
    let Scope {
        options,
        now,
        minimum_id,
    } = *scope;
    if options.skip_media_remove {
        return Ok(());
    }
    let started = Instant::now();
    let created_before = cutoff(options.days - 1.0, now)?;
    summary.messages.push(
        "Beginning removal of now-orphaned media attachments to free up disk space...".to_owned(),
    );
    let mut after_id = minimum_id;
    loop {
        let rows = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {MEDIA_COLUMNS} FROM media_attachments \
             WHERE status_id IS NULL AND scheduled_status_id IS NULL AND created_at < $1 AND id > $2 \
             ORDER BY id LIMIT $3"
        )))
        .bind(created_before.naive_utc())
        .bind(after_id)
        .bind(options.batch_size)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            break;
        }
        after_id = rows[rows.len() - 1].id;
        for row in rows {
            summary.media_processed += 1;
            match row
                .destroy(pool, redis, storage, cache_buster_enabled)
                .await
            {
                Ok(()) => summary.media_removed += 1,
                Err(error) => summary
                    .messages
                    .push(format!("Error processing {}: {error}", row.id)),
            }
        }
    }
    summary.messages.push(format!(
        "Done after {}s, removed {} out of {} media_attachments.",
        started.elapsed().as_secs_f64(),
        summary.media_removed,
        summary.media_processed
    ));
    Ok(())
}

async fn remove_conversations(
    pool: &PgPool,
    scope: &Scope<'_>,
    summary: &mut Summary,
) -> Result<(), Error> {
    let Scope {
        options,
        minimum_id,
        ..
    } = *scope;
    let started = Instant::now();
    let continuing =
        options.continue_previous && table_exists(pool, "conversations_to_be_deleted").await?;
    let operation = async {
        if !continuing {
            summary
                .messages
                .push("Creating temporary database indices...".to_owned());
            sqlx::query(
                "CREATE INDEX CONCURRENTLY IF NOT EXISTS index_statuses_conversation_id ON statuses (conversation_id)",
            )
            .execute(pool)
            .await?;
            summary.messages.push(
                "Extract the deletion target from conversations... This might take a while..."
                    .to_owned(),
            );
            reset_id_table(pool, "conversations_to_be_deleted").await?;
            sqlx::query(
                "INSERT INTO conversations_to_be_deleted (id) \
                 SELECT id FROM conversations WHERE id > $1 AND NOT EXISTS \
                 (SELECT 1 FROM statuses WHERE statuses.conversation_id = conversations.id)",
            )
            .bind(minimum_id)
            .execute(pool)
            .await?;
            summary.messages.push(
                "Removing temporary database indices to restore write performance...".to_owned(),
            );
            sqlx::query("DROP INDEX IF EXISTS index_statuses_conversation_id")
                .execute(pool)
                .await?;
        }
        summary
            .messages
            .push("Beginning orphans removal... This might take a while...".to_owned());
        let mut after_id = minimum_id;
        loop {
            let ids = id_batch(
                pool,
                "conversations_to_be_deleted",
                after_id,
                options.batch_size,
            )
            .await?;
            if ids.is_empty() {
                break;
            }
            after_id = ids[ids.len() - 1];
            summary.conversations_processed += ids.len();
            summary.conversations_removed +=
                sqlx::query("DELETE FROM conversations WHERE id = ANY($1)")
                    .bind(&ids)
                    .execute(pool)
                    .await?
                    .rows_affected();
        }
        sqlx::query("DROP TABLE conversations_to_be_deleted")
            .execute(pool)
            .await?;
        summary.messages.push(format!(
            "Done after {}s, removed {} out of {} conversations.",
            started.elapsed().as_secs_f64(),
            summary.conversations_removed,
            summary.conversations_processed
        ));
        Ok::<(), Error>(())
    }
    .await;
    summary
        .messages
        .push("Removing temporary database indices to restore write performance...".to_owned());
    let cleanup = sqlx::query("DROP INDEX IF EXISTS index_statuses_conversation_id")
        .execute(pool)
        .await;
    operation?;
    cleanup?;
    Ok(())
}

pub async fn remove(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    cache_buster_enabled: bool,
    options: &Options,
    now: DateTime<Utc>,
) -> Result<Summary, Error> {
    remove_after(
        pool,
        redis,
        storage,
        cache_buster_enabled,
        options,
        now,
        i64::MIN,
    )
    .await
}

pub async fn remove_after(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    cache_buster_enabled: bool,
    options: &Options,
    now: DateTime<Utc>,
    minimum_id: i64,
) -> Result<Summary, Error> {
    validate(options)?;
    let mut lock = pool.acquire().await?;
    sqlx::query("SELECT pg_advisory_lock(hashtext('tootctl statuses remove'))")
        .execute(&mut *lock)
        .await?;
    let mut summary = Summary::default();
    let scope = Scope {
        options,
        now,
        minimum_id,
    };
    let result = async {
        remove_statuses(pool, &scope, &mut summary).await?;
        analyze(pool, "statuses", options.compress_database, &mut summary).await?;
        remove_media(
            pool,
            redis,
            storage,
            cache_buster_enabled,
            &scope,
            &mut summary,
        )
        .await?;
        remove_conversations(pool, &scope, &mut summary).await?;
        analyze(
            pool,
            "conversations",
            options.compress_database,
            &mut summary,
        )
        .await?;
        Ok::<(), Error>(())
    }
    .await;
    let unlock = sqlx::query("SELECT pg_advisory_unlock(hashtext('tootctl statuses remove'))")
        .execute(&mut *lock)
        .await;
    result?;
    unlock?;
    Ok(summary)
}
