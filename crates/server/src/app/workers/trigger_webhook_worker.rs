use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{self, Renderer};
use crate::app::presenters::webhooks_presenter::event_presenter::EventPresenter;
use crate::app::serializers::rest_hydrate;
use crate::app::services::webhook_service;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::report::Report;
use crate::models::status::StatusRow;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    event: &str,
    class_name: &str,
    id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let Some(object) = serialized_object(pool, redis, renderer, class_name, id, now).await? else {
        return Ok(());
    };

    webhook_service::call(pool, redis, &EventPresenter::new(event, Some(object))).await?;
    Ok(())
}

async fn serialized_object(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    class_name: &str,
    id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Option<crate::app::serializers::ap_serializer::Doc>> {
    match class_name {
        "Account" => {
            let Some(row) = account::find_by_id(pool, id).await? else {
                return Ok(None);
            };
            Ok(Some(
                rest_hydrate::admin_account(pool, redis, renderer, &row).await?,
            ))
        }
        "Report" => {
            let report = match Report::find(pool, id).await {
                Ok(report) => report,
                Err(AppError::NotFound) => return Ok(None),
                Err(error) => return Err(error),
            };
            Ok(Some(
                rest_hydrate::admin_report(pool, redis, renderer, &report, now).await?,
            ))
        }
        "Status" => {
            // `default_scope { kept }`: a discarded status is not found.
            let Some(row) = StatusRow::find_by_id(pool, id)
                .await?
                .filter(|row| row.deleted_at.is_none())
            else {
                return Ok(None);
            };
            Ok(Some(
                inline_renderer::status_doc(pool, redis, renderer, &row, false, now).await?,
            ))
        }
        _ => Ok(None),
    }
}
