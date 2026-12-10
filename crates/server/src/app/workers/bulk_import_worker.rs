use crate::app::services::bulk_import_service::{self, Context};
use crate::error::AppResult;
use crate::models::bulk_import::{BulkImport, State};

pub async fn perform(context: &mut Context<'_>, import_id: i64) -> AppResult<()> {
    let import = BulkImport::find(context.pool, import_id).await?;
    let import = import.set_state(context.pool, State::InProgress).await?;

    bulk_import_service::call(context, &import).await?;
    Ok(())
}
