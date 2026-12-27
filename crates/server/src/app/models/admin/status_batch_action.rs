use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const TYPES: [&str; 2] = ["report", "remove_from_report"];

pub async fn status_account_ids(pool: &PgPool, status_ids: &[i64]) -> AppResult<Vec<(i64, i64)>> {
    Ok(sqlx::query_as::<_, (i64, i64)>(
        "SELECT id, account_id FROM statuses WHERE id = ANY($1) ORDER BY id",
    )
    .bind(status_ids)
    .fetch_all(pool)
    .await?)
}

pub async fn target_account_id(pool: &PgPool, status_ids: &[i64]) -> AppResult<Option<i64>> {
    Ok(status_account_ids(pool, status_ids)
        .await?
        .first()
        .map(|(_, account_id)| *account_id))
}

pub async fn allowed_status_ids(
    pool: &PgPool,
    report_target_account_id: i64,
    current_account_id: i64,
    status_ids: &[i64],
) -> AppResult<Vec<i64>> {
    let visible = crate::app::lib::account_statuses_filter::results_for(
        pool,
        report_target_account_id,
        Some(current_account_id),
        crate::app::lib::account_statuses_filter::Params::default(),
        crate::app::lib::account_statuses_filter::Audience::Admin,
    )
    .await?;
    Ok(status_ids
        .iter()
        .copied()
        .filter(|id| visible.contains(id))
        .collect())
}

pub fn merge_report_status_ids(existing: &[i64], allowed: &[i64]) -> Vec<i64> {
    let mut merged: Vec<i64> = existing.to_vec();
    for id in allowed {
        if !merged.contains(id) {
            merged.push(*id);
        }
    }
    merged
}

pub fn remove_report_status_ids(existing: &[i64], removed: &[i64]) -> Vec<i64> {
    existing
        .iter()
        .filter(|id| !removed.contains(id))
        .copied()
        .collect()
}

pub async fn handle_report(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    root_url: &str,
    current_account_id: i64,
    report_id: Option<i64>,
    status_ids: &[i64],
) -> AppResult<i64> {
    let (report_id, target_account_id, existing) = match report_id {
        Some(report_id) => {
            let report = crate::models::report::Report::find(pool, report_id).await?;
            (
                Some(report.id),
                report.target_account_id,
                report.status_ids.clone(),
            )
        }
        None => {
            let target = target_account_id(pool, status_ids)
                .await?
                .ok_or(AppError::NotFound)?;
            (None, target, Vec::new())
        }
    };

    let allowed =
        allowed_status_ids(pool, target_account_id, current_account_id, status_ids).await?;
    let merged = merge_report_status_ids(&existing, &allowed);

    match report_id {
        Some(report_id) => {
            sqlx::query("UPDATE reports SET status_ids = $2, updated_at = now() WHERE id = $1")
                .bind(report_id)
                .bind(&merged)
                .execute(pool)
                .await?;
            crate::models::report::Report::updated(redis, &[report_id]).await?;
            Ok(report_id)
        }
        None => Ok(crate::models::report::Report::create(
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
                status_ids: merged,
                forwarded: None,
                uri: None,
            },
            root_url,
        )
        .await?
        .id),
    }
}

pub async fn handle_remove_from_report(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    report_id: Option<i64>,
    status_ids: &[i64],
) -> AppResult<()> {
    let Some(report_id) = report_id else {
        return Ok(());
    };
    let report = crate::models::report::Report::find(pool, report_id).await?;
    let remaining = remove_report_status_ids(&report.status_ids.clone(), status_ids);
    sqlx::query("UPDATE reports SET status_ids = $2, updated_at = now() WHERE id = $1")
        .bind(report_id)
        .bind(&remaining)
        .execute(pool)
        .await?;
    crate::models::report::Report::updated(redis, &[report_id]).await
}

pub async fn process_action(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    root_url: &str,
    action_type: &str,
    current_account_id: i64,
    report_id: Option<i64>,
    status_ids: &[i64],
) -> AppResult<Option<i64>> {
    if status_ids.is_empty() {
        return Ok(report_id);
    }
    match action_type {
        "report" => handle_report(
            pool,
            redis,
            root_url,
            current_account_id,
            report_id,
            status_ids,
        )
        .await
        .map(Some),
        "remove_from_report" => {
            handle_remove_from_report(pool, redis, report_id, status_ids).await?;
            Ok(report_id)
        }
        _ => Ok(report_id),
    }
}
