use serde_json::json;
use sqlx::PgPool;

use crate::app::chewy::Index;
use crate::config::chewy::Elasticsearch;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Elasticsearch(#[from] crate::config::chewy::Error),
}

pub async fn perform(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    account_id: i64,
) -> Result<(), Error> {
    if !elasticsearch.enabled {
        return Ok(());
    }
    let indexable: Option<bool> = sqlx::query_scalar("SELECT indexable FROM accounts WHERE id=$1")
        .bind(account_id)
        .fetch_optional(pool)
        .await?;
    if indexable != Some(false) {
        return Ok(());
    }
    elasticsearch
        .delete_by_query(
            Index::PublicStatuses,
            &json!({ "term": { "account_id": account_id } }),
        )
        .await?;
    Ok(())
}
