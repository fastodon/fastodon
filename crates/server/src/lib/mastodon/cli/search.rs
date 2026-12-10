use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::chewy::{importer, Index};
use crate::config::chewy::Elasticsearch;

pub const INDICES: [Index; 5] = [
    Index::Instances,
    Index::Accounts,
    Index::Tags,
    Index::PublicStatuses,
    Index::Statuses,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub concurrency: i64,
    pub batch_size: i64,
    pub only: Option<Vec<Index>>,
    pub import: bool,
    pub clean: bool,
    pub reset_chewy: bool,
    pub only_mapping: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            concurrency: 5,
            batch_size: 100,
            only: None,
            import: true,
            clean: true,
            reset_chewy: false,
            only_mapping: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResultSummary {
    pub estimate: i64,
    pub indexed: usize,
    pub deleted: usize,
    pub mappings_updated: usize,
    pub indexes_rebuilt: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot run with this concurrency setting, must be at least 1")]
    InvalidConcurrency,
    #[error("Cannot run with this batch_size setting, must be at least 1")]
    InvalidBatchSize,
    #[error(transparent)]
    Import(#[from] importer::Error),
    #[error(transparent)]
    Elasticsearch(#[from] crate::config::chewy::Error),
}

impl Error {
    pub fn user_message(&self) -> String {
        if matches!(
            self,
            Self::Elasticsearch(crate::config::chewy::Error::Status { .. })
        ) {
            format!(
                "There was an issue connecting to the search server. Make sure the\n\
                 server is configured and running correctly, and that the environment\n\
                 variable settings match what the server is expecting.\n\n{self}"
            )
        } else {
            self.to_string()
        }
    }
}

pub fn index_named(name: &str) -> Option<Index> {
    match name {
        "instances" => Some(Index::Instances),
        "accounts" => Some(Index::Accounts),
        "tags" => Some(Index::Tags),
        "statuses" => Some(Index::Statuses),
        "public_statuses" => Some(Index::PublicStatuses),
        _ => None,
    }
}

pub fn validate(options: &Options) -> Result<(), Error> {
    if options.concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    if options.batch_size < 1 {
        return Err(Error::InvalidBatchSize);
    }
    Ok(())
}

pub async fn deploy(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
    options: &Options,
    now: DateTime<Utc>,
) -> Result<ResultSummary, Error> {
    validate(options)?;
    let concurrency =
        usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let batch_size = usize::try_from(options.batch_size).map_err(|_| Error::InvalidBatchSize)?;
    let indices = options.only.as_deref().unwrap_or(&INDICES);
    let mut summary = ResultSummary::default();

    if options.reset_chewy {
        elasticsearch.reset_specifications().await?;
    }

    if options.only_mapping {
        for index in indices {
            if elasticsearch.specification_changed(*index).await? {
                elasticsearch.update_specification(*index).await?;
                elasticsearch.lock_specification(*index).await?;
                summary.mappings_updated += 1;
            }
        }
        return Ok(summary);
    }

    for index in indices {
        if elasticsearch.specification_changed(*index).await? {
            elasticsearch.purge_index(*index).await?;
            elasticsearch.lock_specification(*index).await?;
            summary.indexes_rebuilt += 1;
        }
        summary.estimate += importer::estimate(pool, *index).await?;
    }

    for index in indices {
        let work = async {
            importer::optimize_for_import(elasticsearch, *index).await?;
            let mut outcome = importer::Outcome::default();
            if options.import {
                outcome.add(
                    importer::import_all_concurrent(
                        pool,
                        redis,
                        elasticsearch,
                        *index,
                        batch_size,
                        concurrency,
                        now,
                    )
                    .await?,
                );
            }
            if options.clean {
                outcome.add(
                    importer::clean_up_concurrent(
                        pool,
                        elasticsearch,
                        *index,
                        batch_size,
                        concurrency,
                    )
                    .await?,
                );
            }
            Ok::<_, importer::Error>(outcome)
        }
        .await;
        importer::optimize_for_search(elasticsearch, *index).await?;
        let outcome = work?;
        summary.indexed += outcome.indexed;
        summary.deleted += outcome.deleted;
    }

    Ok(summary)
}
