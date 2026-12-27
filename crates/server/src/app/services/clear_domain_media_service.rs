use sqlx::PgPool;

use crate::app::lib::attachment_batch::{AttachedRecord, AttachmentBatch};
use crate::config::env::Env;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::domain_block::DomainBlock;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::support::paperclip::attachment::Options;
use crate::support::paperclip::storage::Backend;

const BATCH_SIZE: i64 = 1_000;

pub async fn call(
    pool: &PgPool,
    domain_block: &DomainBlock,
    options: &Options,
    backend: &Backend,
    env: &Env,
) -> AppResult<()> {
    if !domain_block.reject_media {
        return Ok(());
    }

    clear_account_images(pool, &domain_block.domain, options, backend, env).await?;
    clear_account_attachments(pool, &domain_block.domain, options, backend, env).await?;
    crate::app::workers::purge_custom_emoji_worker::perform(
        pool,
        &domain_block.domain,
        options,
        backend,
        env,
    )
    .await
}

fn pattern(domain: &str) -> String {
    format!("%.{domain}")
}

async fn clear_account_images(
    pool: &PgPool,
    domain: &str,
    options: &Options,
    backend: &Backend,
    env: &Env,
) -> AppResult<()> {
    let mut after_id = 0_i64;
    loop {
        let batch = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM accounts \
             WHERE {} AND accounts.id > $2 ORDER BY accounts.id ASC LIMIT $3",
            crate::models::account::COLUMNS,
            crate::models::account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE
        )))
        .bind(pattern(domain))
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if batch.is_empty() {
            return Ok(());
        }
        after_id = batch[batch.len() - 1].id;

        let records: Vec<&dyn AttachedRecord> =
            batch.iter().map(|row| row as &dyn AttachedRecord).collect();
        AttachmentBatch::new("Account", &records, options, env)?
            .clear(pool, backend)
            .await?;
    }
}

async fn clear_account_attachments(
    pool: &PgPool,
    domain: &str,
    options: &Options,
    backend: &Backend,
    env: &Env,
) -> AppResult<()> {
    let mut after_id = 0_i64;
    loop {
        let batch = sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments \
             INNER JOIN accounts ON accounts.id = media_attachments.account_id \
             WHERE {} AND media_attachments.id > $2 \
             ORDER BY media_attachments.id ASC LIMIT $3",
            media_attachment_columns(),
            crate::models::account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE
        )))
        .bind(pattern(domain))
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if batch.is_empty() {
            return Ok(());
        }
        after_id = batch[batch.len() - 1].id;

        let records: Vec<&dyn AttachedRecord> =
            batch.iter().map(|row| row as &dyn AttachedRecord).collect();
        AttachmentBatch::new("MediaAttachment", &records, options, env)?
            .clear(pool, backend)
            .await?;
    }
}

fn media_attachment_columns() -> String {
    crate::models::media_attachment::COLUMNS
        .split(", ")
        .map(|column| format!("media_attachments.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}
