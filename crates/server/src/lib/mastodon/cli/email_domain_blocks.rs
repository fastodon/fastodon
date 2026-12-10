use std::future::Future;

use sqlx::PgPool;

use crate::app::lib::domain_resource;
use crate::error::AppError;
use crate::models::email_domain_block::EmailDomainBlockRow;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListOptions {
    pub only_blocked: bool,
    pub only_with_approval: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AddOptions {
    pub with_dns_records: bool,
    pub allow_with_approval: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddSummary {
    pub messages: Vec<String>,
    pub processed: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoveSummary {
    pub messages: Vec<String>,
    pub processed: u64,
    pub skipped: usize,
    pub failed: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot specify both --only-blocked and --only-with-approval")]
    ConflictingFilters,
    #[error("No domain(s) given")]
    NoDomains,
    #[error(transparent)]
    Application(#[from] AppError),
}

fn duplicate(error: &AppError) -> bool {
    matches!(error, AppError::Validation(message) if message == "Domain has already been taken")
}

pub async fn list(pool: &PgPool, options: ListOptions) -> Result<Vec<String>, Error> {
    if options.only_blocked && options.only_with_approval {
        return Err(Error::ConflictingFilters);
    }
    let filter = if options.only_blocked {
        Some(false)
    } else if options.only_with_approval {
        Some(true)
    } else {
        None
    };
    let mut lines = Vec::new();
    for parent in EmailDomainBlockRow::parents_filtered(pool, filter).await? {
        lines.push(parent.domain);
        for child in EmailDomainBlockRow::children(pool, parent.id).await? {
            lines.push(format!("  {}", child.domain));
        }
    }
    Ok(lines)
}

pub async fn add(
    pool: &PgPool,
    domains: &[String],
    options: AddOptions,
) -> Result<AddSummary, Error> {
    add_with_resolver(pool, domains, options, |domain| async move {
        domain_resource::resolve_mx(&domain).await
    })
    .await
}

pub async fn add_with_resolver<F, Fut>(
    pool: &PgPool,
    domains: &[String],
    options: AddOptions,
    resolver: F,
) -> Result<AddSummary, Error>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Vec<String>>,
{
    if domains.is_empty() {
        return Err(Error::NoDomains);
    }
    let mut summary = AddSummary::default();

    for domain in domains {
        let normalized = EmailDomainBlockRow::normalize(domain)?;
        if EmailDomainBlockRow::exists_for_domain(pool, &normalized).await? {
            summary
                .messages
                .push(format!("{domain} is already blocked."));
            summary.skipped += 1;
            continue;
        }
        let other_domains = if options.with_dns_records {
            resolver(domain.clone()).await
        } else {
            Vec::new()
        };
        let parent =
            match EmailDomainBlockRow::create(pool, &normalized, options.allow_with_approval, None)
                .await
            {
                Ok(parent) => parent,
                Err(error) if duplicate(&error) => {
                    summary
                        .messages
                        .push(format!("{domain} is already blocked."));
                    summary.skipped += 1;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
        summary.processed += 1;
        let mut seen = Vec::new();
        for hostname in other_domains {
            if seen.contains(&hostname) {
                continue;
            }
            seen.push(hostname.clone());
            let normalized = EmailDomainBlockRow::normalize(&hostname)?;
            if EmailDomainBlockRow::exists_for_domain(pool, &normalized).await? {
                summary
                    .messages
                    .push(format!("{hostname} is already blocked."));
                summary.skipped += 1;
                continue;
            }
            match EmailDomainBlockRow::create(
                pool,
                &normalized,
                options.allow_with_approval,
                Some(parent.id),
            )
            .await
            {
                Ok(_) => summary.processed += 1,
                Err(error) if duplicate(&error) => {
                    summary
                        .messages
                        .push(format!("{hostname} is already blocked."));
                    summary.skipped += 1;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    Ok(summary)
}

pub async fn remove(pool: &PgPool, domains: &[String]) -> Result<RemoveSummary, Error> {
    if domains.is_empty() {
        return Err(Error::NoDomains);
    }
    let mut summary = RemoveSummary::default();
    for domain in domains {
        let Some(entry) = EmailDomainBlockRow::find_by_domain(pool, domain).await? else {
            summary
                .messages
                .push(format!("{domain} is not yet blocked."));
            summary.skipped += 1;
            continue;
        };
        summary.processed += entry.destroy_tree(pool).await?;
    }
    Ok(summary)
}

pub fn add_summary(summary: &AddSummary) -> String {
    format!("Added {}, skipped {}", summary.processed, summary.skipped)
}

pub fn remove_summary(summary: &RemoveSummary) -> String {
    format!(
        "Removed {}, skipped {}, failed {}",
        summary.processed, summary.skipped, summary.failed
    )
}
