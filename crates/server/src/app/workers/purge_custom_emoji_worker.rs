use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

use crate::app::lib::attachment_batch::{AttachedRecord, AttachmentBatch};
use crate::config::env::Env;
use crate::error::{AppError, AppResult};
use crate::models::custom_emoji::{self, CustomEmojiRow};
use crate::support::paperclip::attachment::Options;
use crate::support::paperclip::storage::Backend;

const BATCH_SIZE: i64 = 1_000;

pub async fn perform(
    pool: &PgPool,
    domain: &str,
    options: &Options,
    backend: &Backend,
    env: &Env,
) -> AppResult<()> {
    if is_blank(domain) {
        return Ok(());
    }

    let mut after_id = 0_i64;
    loop {
        let batch = sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {columns} FROM custom_emojis \
             WHERE (domain = $1 OR domain ILIKE $2) AND id > $3 ORDER BY id ASC LIMIT $4",
            columns = custom_emoji::COLUMNS
        )))
        .bind(domain)
        .bind(format!(
            "%.{}",
            crate::models::application_record::sanitize_sql_like(domain)
        ))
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
        AttachmentBatch::new("CustomEmoji", &records, options, env)
            .map_err(internal)?
            .delete(pool, backend)
            .await
            .map_err(internal)?;
    }
}

fn internal(error: crate::app::lib::attachment_batch::Error) -> AppError {
    AppError::Internal(error.to_string())
}
