use sqlx::PgPool;

use crate::app::chewy::importer::{self, Outcome};
use crate::config::chewy::Elasticsearch;

pub const SYNC_BATCH_SIZE: usize = 20_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    App(#[from] crate::error::AppError),
    #[error(transparent)]
    Import(#[from] importer::Error),
}

pub async fn perform(pool: &PgPool, elasticsearch: &Elasticsearch) -> Result<Outcome, Error> {
    crate::models::instance::Instance::refresh(pool).await?;
    if !elasticsearch.enabled {
        return Ok(Outcome::default());
    }
    Ok(importer::sync_instances(pool, elasticsearch, SYNC_BATCH_SIZE).await?)
}
