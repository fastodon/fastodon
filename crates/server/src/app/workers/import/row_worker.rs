use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::bulk_import_row_service;
use crate::error::{AppError, AppResult};
use crate::models::bulk_import::BulkImport;
use crate::models::bulk_import_row::BulkImportRow;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    row_id: i64,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    payload_context: &crate::app::serializers::ap_hydrate::PayloadContext<'_>,
) -> AppResult<()> {
    let row = match BulkImportRow::find(context.pool, row_id).await {
        Ok(row) => row,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    let import = BulkImport::find(context.pool, row.bulk_import_id).await?;
    let Some(import_type) = import.import_type() else {
        return Ok(());
    };
    let account = crate::models::account::find(context.pool, import.account_id).await?;
    let data = row.data.clone().unwrap_or(serde_json::Value::Null);

    let imported = bulk_import_row_service::call(
        verifier,
        context,
        storage,
        &bulk_import_row_service::ImportRow {
            account: &account,
            import_type,
            data: &data,
        },
        renderer,
        payload_context,
    )
    .await?;

    mark_as_processed(context.pool, &row, imported).await
}

async fn mark_as_processed(
    pool: &sqlx::PgPool,
    row: &BulkImportRow,
    imported: bool,
) -> AppResult<()> {
    let bulk_import_id = row.bulk_import_id;
    if imported {
        row.destroy(pool).await?;
    }
    BulkImport::progress(pool, bulk_import_id, imported).await?;
    Ok(())
}

pub async fn retries_exhausted(pool: &sqlx::PgPool, row_id: i64) -> AppResult<()> {
    let bulk_import_id: Option<i64> =
        sqlx::query_scalar("SELECT bulk_import_id FROM bulk_import_rows WHERE id = $1")
            .bind(row_id)
            .fetch_optional(pool)
            .await?;
    let Some(bulk_import_id) = bulk_import_id else {
        return Ok(());
    };
    BulkImport::progress(pool, bulk_import_id, false).await?;
    Ok(())
}
