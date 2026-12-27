use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

use crate::error::AppError;
use crate::models::ip_block::{IpBlock, Severity};
use crate::vendor::cidr::Cidr;

#[derive(Debug, Clone, PartialEq)]
pub struct AddOptions {
    pub severity: Severity,
    pub comment: Option<String>,
    pub duration: Option<f64>,
    pub force: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddSummary {
    pub messages: Vec<String>,
    pub processed: usize,
    pub skipped: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoveSummary {
    pub messages: Vec<String>,
    pub processed: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Plain,
    Nginx,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("No IP(s) given")]
    NoAddresses,
    #[error("Invalid duration")]
    InvalidDuration,
    #[error(transparent)]
    Application(#[from] AppError),
}

fn duration(value: Option<f64>) -> Result<Option<i64>, Error> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.trunc();
    if !value.is_finite() || value < i64::MIN as f64 || value > i64::MAX as f64 {
        return Err(Error::InvalidDuration);
    }
    Ok(Some(value as i64))
}

pub async fn add(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    addresses: &[String],
    options: &AddOptions,
) -> Result<AddSummary, Error> {
    if addresses.is_empty() {
        return Err(Error::NoAddresses);
    }
    let mut summary = AddSummary::default();
    let comment = options.comment.as_deref().filter(|value| !is_blank(value));
    let expires_in = duration(options.duration)?;

    for address in addresses {
        let Ok(ip) = Cidr::parse(address) else {
            summary.messages.push(format!("{address} is invalid"));
            summary.failed += 1;
            continue;
        };
        let existing = IpBlock::find_by_ip(pool, ip).await?;
        if existing.is_some() && !options.force {
            summary
                .messages
                .push(format!("{address} is already blocked"));
            summary.skipped += 1;
            continue;
        }
        let result = match existing {
            Some(block) => {
                block
                    .update(
                        pool,
                        redis,
                        None,
                        Some(options.severity.value()),
                        comment,
                        Some(expires_in),
                    )
                    .await
            }
            None => {
                IpBlock::create(
                    pool,
                    redis,
                    Some(ip),
                    Some(options.severity.value()),
                    comment.unwrap_or(""),
                    expires_in,
                )
                .await
            }
        };
        match result {
            Ok(_) => summary.processed += 1,
            // `save` returns false on a validation error.
            Err(AppError::Validation(_) | AppError::RecordInvalid(_)) => {
                summary
                    .messages
                    .push(format!("{address} could not be saved"));
                summary.failed += 1;
            }
            Err(error) => return Err(error.into()),
        }
    }

    Ok(summary)
}

pub async fn remove(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    addresses: &[String],
    force: bool,
) -> Result<RemoveSummary, Error> {
    if addresses.is_empty() {
        return Err(Error::NoAddresses);
    }
    let mut summary = RemoveSummary::default();

    for address in addresses {
        let Ok(ip) = Cidr::parse(address) else {
            summary.messages.push(format!("{address} is invalid"));
            summary.skipped += 1;
            continue;
        };
        let blocks = if force {
            IpBlock::containing_cidr(pool, ip).await?
        } else {
            IpBlock::find_by_ip(pool, ip).await?.into_iter().collect()
        };
        if blocks.is_empty() {
            summary
                .messages
                .push(format!("{address} is not yet blocked"));
            summary.skipped += 1;
            continue;
        }
        for block in blocks {
            block.destroy(pool, redis).await?;
        }
        summary.processed += 1;
    }

    Ok(summary)
}

pub async fn export(pool: &PgPool, format: ExportFormat) -> Result<Vec<String>, Error> {
    Ok(IpBlock::severity_no_access(pool)
        .await?
        .into_iter()
        .map(|block| match format {
            ExportFormat::Plain => block.to_cidr(),
            ExportFormat::Nginx => format!("deny {};", block.to_cidr()),
        })
        .collect())
}

pub fn add_summary(summary: &AddSummary) -> String {
    format!(
        "Added {}, skipped {}, failed {}",
        summary.processed, summary.skipped, summary.failed
    )
}

pub fn remove_summary(summary: &RemoveSummary) -> String {
    format!("Removed {}, skipped {}", summary.processed, summary.skipped)
}
