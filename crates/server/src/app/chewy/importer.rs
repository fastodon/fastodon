use std::collections::HashMap;

use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use super::Index;
use crate::config::chewy::Elasticsearch;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    App(#[from] crate::error::AppError),
    #[error(transparent)]
    Elasticsearch(#[from] crate::config::chewy::Error),
    #[error("instance documents require domain identifiers")]
    DomainIdentifiersRequired,
    #[error("invalid index document identifier: {0}")]
    InvalidIdentifier(String),
    #[error("import task failed: {0}")]
    Join(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    pub indexed: usize,
    pub deleted: usize,
}

impl Outcome {
    pub fn add(&mut self, other: Self) {
        self.indexed += other.indexed;
        self.deleted += other.deleted;
    }
}

fn index_operation(index_name: &str, id: Value, document: Value) -> [Value; 2] {
    [
        json!({ "index": { "_index": index_name, "_id": id } }),
        document,
    ]
}

fn delete_operation(index_name: &str, id: Value) -> Value {
    json!({ "delete": { "_index": index_name, "_id": id } })
}

async fn documents_by_id(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    index: Index,
    ids: &[i64],
    now: DateTime<Utc>,
) -> Result<HashMap<i64, Value>, Error> {
    let mut documents = HashMap::new();
    match index {
        Index::Accounts => {
            for account in super::accounts_index::scope(pool, Some(ids)).await? {
                documents.insert(
                    account.id,
                    super::accounts_index::document(pool, &account).await?,
                );
            }
        }
        Index::PublicStatuses => {
            for status in super::public_statuses_index::scope(pool, Some(ids)).await? {
                documents.insert(
                    status.id,
                    super::public_statuses_index::document(pool, &status).await?,
                );
            }
        }
        Index::Statuses => {
            for status in super::statuses_index::scope(pool, Some(ids)).await? {
                if let Some(document) = super::statuses_index::document(pool, &status).await? {
                    documents.insert(status.id, document);
                }
            }
        }
        Index::Tags => {
            for tag in super::tags_index::scope(pool, Some(ids)).await? {
                documents.insert(tag.id, super::tags_index::document(redis, &tag, now).await?);
            }
        }
        Index::Instances => {}
    }
    Ok(documents)
}

pub async fn id_operations(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
    index: Index,
    ids: &[i64],
    now: DateTime<Utc>,
) -> Result<(Vec<Value>, Outcome), Error> {
    if index == Index::Instances {
        return Err(Error::DomainIdentifiersRequired);
    }
    let documents = documents_by_id(pool, redis, index, ids, now).await?;
    let index_name = elasticsearch.index_name(index.base_name());
    let mut operations = Vec::with_capacity(ids.len() * 2);
    let mut outcome = Outcome::default();
    for id in ids {
        if let Some(document) = documents.get(id) {
            operations.extend(index_operation(
                &index_name,
                Value::from(*id),
                document.clone(),
            ));
            outcome.indexed += 1;
        } else {
            operations.push(delete_operation(&index_name, Value::from(*id)));
            outcome.deleted += 1;
        }
    }
    Ok((operations, outcome))
}

pub async fn import_ids(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
    index: Index,
    ids: &[i64],
    now: DateTime<Utc>,
) -> Result<Outcome, Error> {
    let (operations, outcome) = id_operations(pool, redis, elasticsearch, index, ids, now).await?;
    if !operations.is_empty() {
        elasticsearch.bulk(&operations).await?;
    }
    Ok(outcome)
}

pub async fn domain_operations(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    domains: &[String],
) -> Result<(Vec<Value>, Outcome), Error> {
    let searchable = super::instances_index::scope(pool)
        .await?
        .into_iter()
        .map(|instance| (instance.domain.clone(), instance))
        .collect::<HashMap<_, _>>();
    let index_name = elasticsearch.index_name(Index::Instances.base_name());
    let mut operations = Vec::with_capacity(domains.len() * 2);
    let mut outcome = Outcome::default();
    for domain in domains {
        if let Some(instance) = searchable.get(domain) {
            operations.extend(index_operation(
                &index_name,
                Value::String(domain.clone()),
                super::instances_index::document(instance),
            ));
            outcome.indexed += 1;
        } else {
            operations.push(delete_operation(&index_name, Value::String(domain.clone())));
            outcome.deleted += 1;
        }
    }
    Ok((operations, outcome))
}

pub async fn import_domains(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    domains: &[String],
) -> Result<Outcome, Error> {
    let (operations, outcome) = domain_operations(pool, elasticsearch, domains).await?;
    if !operations.is_empty() {
        elasticsearch.bulk(&operations).await?;
    }
    Ok(outcome)
}

pub async fn sync_instances(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    batch_size: usize,
) -> Result<Outcome, Error> {
    let source = super::instances_index::scope(pool)
        .await?
        .into_iter()
        .map(|instance| instance.domain)
        .collect::<Vec<_>>();
    let indexed = elasticsearch
        .scroll_ids(Index::Instances, batch_size.max(1))
        .await?
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    let source_set = source.iter().collect::<std::collections::HashSet<_>>();
    let indexed_set = indexed.iter().collect::<std::collections::HashSet<_>>();
    let changed = source
        .iter()
        .filter(|domain| !indexed_set.contains(domain))
        .chain(indexed.iter().filter(|domain| !source_set.contains(domain)))
        .cloned()
        .collect::<Vec<_>>();
    import_domains(pool, elasticsearch, &changed).await
}

pub async fn optimize_for_import(elasticsearch: &Elasticsearch, index: Index) -> Result<(), Error> {
    elasticsearch
        .set_refresh_interval(index, Value::from(-1))
        .await?;
    Ok(())
}

pub async fn optimize_for_search(elasticsearch: &Elasticsearch, index: Index) -> Result<(), Error> {
    let settings = index.settings(elasticsearch.preset);
    let refresh_interval = settings["settings"]["index"]["refresh_interval"]
        .as_str()
        .unwrap_or("30s")
        .to_owned();
    elasticsearch
        .set_refresh_interval(index, Value::String(refresh_interval))
        .await?;
    Ok(())
}

pub async fn estimate(pool: &PgPool, index: Index) -> Result<i64, Error> {
    let relation = match index {
        Index::Accounts => "accounts",
        Index::Instances => "instances",
        Index::PublicStatuses | Index::Statuses => "statuses",
        Index::Tags => "tags",
    };
    let estimate: Option<f32> =
        sqlx::query_scalar("SELECT reltuples FROM pg_class WHERE relname=$1 ORDER BY oid LIMIT 1")
            .bind(relation)
            .fetch_optional(pool)
            .await
            .map_err(crate::error::AppError::from)?;
    Ok(estimate.unwrap_or(0.0).max(0.0) as i64)
}

pub async fn import_all(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
    index: Index,
    batch_size: usize,
    now: DateTime<Utc>,
) -> Result<Outcome, Error> {
    import_all_concurrent(pool, redis, elasticsearch, index, batch_size, 1, now).await
}

pub async fn import_all_concurrent(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
    index: Index,
    batch_size: usize,
    concurrency: usize,
    now: DateTime<Utc>,
) -> Result<Outcome, Error> {
    let batch_size = i64::try_from(batch_size.max(1)).unwrap_or(i64::MAX);
    let scopes: &[&str] = match index {
        Index::Accounts => &[
            "SELECT accounts.id,accounts.id FROM accounts \
             LEFT JOIN users ON users.account_id=accounts.id \
             WHERE accounts.id>$1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
               AND accounts.moved_to_account_id IS NULL \
               AND (accounts.domain IS NOT NULL OR \
                    (users.approved=TRUE AND users.confirmed_at IS NOT NULL)) \
             ORDER BY accounts.id LIMIT $2",
        ],
        Index::Tags => &[
            "SELECT id,id FROM tags WHERE id>$1 AND (listable=TRUE OR listable IS NULL) \
               AND LENGTH(name)<=512 ORDER BY id LIMIT $2",
        ],
        Index::PublicStatuses => &[
            "SELECT statuses.id,statuses.id FROM statuses \
             JOIN accounts ON accounts.id=statuses.account_id \
             WHERE statuses.id>$1 AND statuses.deleted_at IS NULL \
               AND statuses.reblog_of_id IS NULL AND statuses.visibility=0 \
               AND accounts.indexable=TRUE ORDER BY statuses.id LIMIT $2",
        ],
        Index::Statuses => &[
            "SELECT id,COALESCE(reblog_of_id,id) FROM statuses \
             WHERE id>$1 AND deleted_at IS NULL AND (local=TRUE OR uri IS NULL) \
             ORDER BY id LIMIT $2",
            "SELECT mentions.id,mentions.status_id FROM mentions \
             JOIN accounts ON accounts.id=mentions.account_id \
             WHERE mentions.id>$1 AND mentions.silent=FALSE AND accounts.domain IS NULL \
             ORDER BY mentions.id LIMIT $2",
            "SELECT favourites.id,favourites.status_id FROM favourites \
             JOIN accounts ON accounts.id=favourites.account_id \
             WHERE favourites.id>$1 AND accounts.domain IS NULL \
             ORDER BY favourites.id LIMIT $2",
            "SELECT polls.id,polls.status_id FROM polls \
             WHERE polls.id>$1 AND EXISTS(SELECT 1 FROM poll_votes \
               JOIN accounts ON accounts.id=poll_votes.account_id \
               WHERE poll_votes.poll_id=polls.id AND accounts.domain IS NULL) \
             ORDER BY polls.id LIMIT $2",
            "SELECT id,status_id FROM bookmarks WHERE id>$1 ORDER BY id LIMIT $2",
        ],
        Index::Instances => {
            return import_instances(pool, elasticsearch, batch_size, concurrency).await
        }
    };
    let mut outcome = Outcome::default();
    for sql in scopes {
        let mut cursor = 0_i64;
        let mut tasks = tokio::task::JoinSet::new();
        loop {
            let rows: Vec<(i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(*sql))
                .bind(cursor)
                .bind(batch_size)
                .fetch_all(pool)
                .await
                .map_err(crate::error::AppError::from)?;
            if rows.is_empty() {
                break;
            }
            cursor = rows.last().unwrap().0;
            let ids = rows.into_iter().map(|(_, id)| id).collect::<Vec<_>>();
            let pool = pool.clone();
            let mut redis = redis.clone();
            let elasticsearch = elasticsearch.clone();
            tasks.spawn(async move {
                import_ids(&pool, &mut redis, &elasticsearch, index, &ids, now).await
            });
            if tasks.len() >= concurrency.max(1) {
                outcome.add(
                    tasks
                        .join_next()
                        .await
                        .unwrap()
                        .map_err(|error| Error::Join(error.to_string()))??,
                );
            }
        }
        while let Some(result) = tasks.join_next().await {
            outcome.add(result.map_err(|error| Error::Join(error.to_string()))??);
        }
    }
    Ok(outcome)
}

async fn import_instances(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    batch_size: i64,
    concurrency: usize,
) -> Result<Outcome, Error> {
    let mut cursor = String::new();
    let mut outcome = Outcome::default();
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        let domains: Vec<String> = sqlx::query_scalar(
            "SELECT instances.domain FROM instances \
             WHERE instances.domain>$1 AND NOT EXISTS(SELECT 1 FROM domain_blocks \
               WHERE domain_blocks.domain=instances.domain) \
             ORDER BY instances.domain LIMIT $2",
        )
        .bind(&cursor)
        .bind(batch_size)
        .fetch_all(pool)
        .await
        .map_err(crate::error::AppError::from)?;
        if domains.is_empty() {
            break;
        }
        cursor = domains.last().unwrap().clone();
        let pool = pool.clone();
        let elasticsearch = elasticsearch.clone();
        tasks.spawn(async move { import_domains(&pool, &elasticsearch, &domains).await });
        if tasks.len() >= concurrency.max(1) {
            outcome.add(
                tasks
                    .join_next()
                    .await
                    .unwrap()
                    .map_err(|error| Error::Join(error.to_string()))??,
            );
        }
    }
    while let Some(result) = tasks.join_next().await {
        outcome.add(result.map_err(|error| Error::Join(error.to_string()))??);
    }
    Ok(outcome)
}

async fn clean_up_batch(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    index: Index,
    index_name: &str,
    document_ids: Vec<String>,
) -> Result<Outcome, Error> {
    let missing = if index == Index::Instances {
        let existing: Vec<String> =
            sqlx::query_scalar("SELECT domain FROM instances WHERE domain=ANY($1)")
                .bind(&document_ids)
                .fetch_all(pool)
                .await
                .map_err(crate::error::AppError::from)?;
        document_ids
            .into_iter()
            .filter(|id| !existing.contains(id))
            .map(Value::String)
            .collect::<Vec<_>>()
    } else {
        let ids = document_ids
            .iter()
            .map(|id| {
                id.parse::<i64>()
                    .map_err(|_| Error::InvalidIdentifier(id.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let table = match index {
            Index::Accounts => "accounts",
            Index::PublicStatuses | Index::Statuses => "statuses",
            Index::Tags => "tags",
            Index::Instances => unreachable!(),
        };
        let existing: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT id FROM {table} WHERE id=ANY($1)"
        )))
        .bind(&ids)
        .fetch_all(pool)
        .await
        .map_err(crate::error::AppError::from)?;
        ids.into_iter()
            .filter(|id| !existing.contains(id))
            .map(Value::from)
            .collect::<Vec<_>>()
    };
    if missing.is_empty() {
        return Ok(Outcome::default());
    }
    let operations = missing
        .into_iter()
        .map(|id| delete_operation(index_name, id))
        .collect::<Vec<_>>();
    let outcome = Outcome {
        indexed: 0,
        deleted: operations.len(),
    };
    elasticsearch.bulk(&operations).await?;
    Ok(outcome)
}

pub async fn clean_up(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    index: Index,
    batch_size: usize,
) -> Result<Outcome, Error> {
    clean_up_concurrent(pool, elasticsearch, index, batch_size, 1).await
}

pub async fn clean_up_concurrent(
    pool: &PgPool,
    elasticsearch: &Elasticsearch,
    index: Index,
    batch_size: usize,
    concurrency: usize,
) -> Result<Outcome, Error> {
    let batches = elasticsearch.scroll_ids(index, batch_size.max(1)).await?;
    let index_name = elasticsearch.index_name(index.base_name());
    let mut outcome = Outcome::default();
    let mut tasks = tokio::task::JoinSet::new();
    for document_ids in batches {
        let pool = pool.clone();
        let elasticsearch = elasticsearch.clone();
        let index_name = index_name.clone();
        tasks.spawn(async move {
            clean_up_batch(&pool, &elasticsearch, index, &index_name, document_ids).await
        });
        if tasks.len() >= concurrency.max(1) {
            outcome.add(
                tasks
                    .join_next()
                    .await
                    .unwrap()
                    .map_err(|error| Error::Join(error.to_string()))??,
            );
        }
    }
    while let Some(result) = tasks.join_next().await {
        outcome.add(result.map_err(|error| Error::Join(error.to_string()))??);
    }
    Ok(outcome)
}
