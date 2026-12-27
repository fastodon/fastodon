use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const TYPES: [&str; 2] = ["report", "remove_from_report"];

pub async fn target_account_id(pool: &PgPool, collection_ids: &[i64]) -> AppResult<Option<i64>> {
    let Some(first) = collection_ids.first() else {
        return Ok(None);
    };
    Ok(
        sqlx::query_scalar("SELECT account_id FROM collections WHERE id = $1")
            .bind(first)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn selected_collection_ids(
    pool: &PgPool,
    report_target_account_id: i64,
    collection_ids: &[i64],
) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM collections WHERE account_id = $1 AND id = ANY($2) ORDER BY id",
    )
    .bind(report_target_account_id)
    .bind(collection_ids)
    .fetch_all(pool)
    .await?)
}

pub async fn report_collection_ids(pool: &PgPool, report_id: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT collection_id FROM collection_reports WHERE report_id = $1 ORDER BY id",
    )
    .bind(report_id)
    .fetch_all(pool)
    .await?)
}

async fn set_report_collections(
    pool: &PgPool,
    report_id: i64,
    collection_ids: &[i64],
) -> AppResult<()> {
    let mut transaction = pool.begin().await?;
    sqlx::query("DELETE FROM collection_reports WHERE report_id = $1 AND collection_id <> ALL($2)")
        .bind(report_id)
        .bind(collection_ids)
        .execute(&mut *transaction)
        .await?;
    for collection_id in collection_ids {
        sqlx::query(
            "INSERT INTO collection_reports (report_id, collection_id, created_at, updated_at) \
             SELECT $1, $2, now(), now() WHERE NOT EXISTS (\
               SELECT 1 FROM collection_reports \
               WHERE report_id = $1 AND collection_id = $2)",
        )
        .bind(report_id)
        .bind(collection_id)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

pub fn union(existing: &[i64], selected: &[i64]) -> Vec<i64> {
    let mut merged = existing.to_vec();
    for id in selected {
        if !merged.contains(id) {
            merged.push(*id);
        }
    }
    merged
}

pub fn difference(existing: &[i64], selected: &[i64]) -> Vec<i64> {
    existing
        .iter()
        .filter(|id| !selected.contains(id))
        .copied()
        .collect()
}

pub async fn add_to_report(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    root_url: &str,
    current_account_id: i64,
    report_id: Option<i64>,
    collection_ids: &[i64],
) -> AppResult<i64> {
    let (report_id, target_account_id) = match report_id {
        Some(report_id) => {
            let report = crate::models::report::Report::find(pool, report_id).await?;
            (Some(report.id), report.target_account_id)
        }
        None => {
            let target = target_account_id(pool, collection_ids)
                .await?
                .ok_or(AppError::NotFound)?;
            (None, target)
        }
    };

    let selected = selected_collection_ids(pool, target_account_id, collection_ids).await?;

    Ok(match report_id {
        Some(report_id) => {
            let existing = report_collection_ids(pool, report_id).await?;
            set_report_collections(pool, report_id, &union(&existing, &selected)).await?;
            crate::models::report::Report::updated(redis, &[report_id]).await?;
            report_id
        }
        None => {
            let id = crate::models::report::Report::create(
                pool,
                redis,
                crate::models::report::NewReport {
                    account_id: current_account_id,
                    target_account_id,
                    application_id: None,
                    category: crate::models::report::Category::Other,
                    comment: String::new(),
                    is_local: true,
                    rule_ids: None,
                    status_ids: Vec::new(),
                    forwarded: None,
                    uri: None,
                },
                root_url,
            )
            .await?
            .id;
            set_report_collections(pool, id, &selected).await?;
            id
        }
    })
}

pub async fn remove_from_report(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    report_id: Option<i64>,
    collection_ids: &[i64],
) -> AppResult<()> {
    let Some(report_id) = report_id else {
        return Ok(());
    };
    let report = crate::models::report::Report::find(pool, report_id).await?;
    let selected = selected_collection_ids(pool, report.target_account_id, collection_ids).await?;
    let existing = report_collection_ids(pool, report_id).await?;
    set_report_collections(pool, report_id, &difference(&existing, &selected)).await?;
    crate::models::report::Report::updated(redis, &[report_id]).await
}

pub async fn process_action(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    root_url: &str,
    action_type: &str,
    current_account_id: i64,
    report_id: Option<i64>,
    collection_ids: Option<&[i64]>,
) -> AppResult<Option<i64>> {
    let Some(collection_ids) = collection_ids else {
        return Ok(report_id);
    };
    match action_type {
        "report" => add_to_report(
            pool,
            redis,
            root_url,
            current_account_id,
            report_id,
            collection_ids,
        )
        .await
        .map(Some),
        "remove_from_report" => {
            remove_from_report(pool, redis, report_id, collection_ids).await?;
            Ok(report_id)
        }
        _ => Ok(report_id),
    }
}
