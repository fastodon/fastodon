use crate::app::services::block_domain_service::{self, Block};
use crate::app::services::delete_account_service::Context;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::domain_block;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    domain_block_id: i64,
    update: bool,
) -> AppResult<()> {
    let Some(record) = domain_block::find_by_id(context.pool, domain_block_id).await? else {
        return Ok(());
    };

    block_domain_service::call(
        context,
        storage,
        &Block {
            id: record.id,
            rule: record.rule,
            created_at: record.created_at,
        },
        update,
    )
    .await
}
