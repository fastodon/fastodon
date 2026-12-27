use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::block::Block;

pub fn delivers_to(target: &AccountRow) -> bool {
    !target.is_local() && target.is_activitypub()
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    target: &AccountRow,
    ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<bool> {
    // `account.unblock!` returns the destroyed block, which `UndoBlockSerializer` then serializes
    // with its own id and uri.
    let Some(block) = Block::find_by_pair(pool, account.id, target.id).await? else {
        return Ok(false);
    };

    block.destroy(pool, redis).await?;

    if delivers_to(target) {
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(crate::app::serializers::ap_hydrate::relation_payload(
                    ctx,
                    account,
                    target,
                    block.id,
                    block.uri.clone(),
                    crate::app::serializers::ap_serializer::undo_block,
                )),
                serde_json::json!(account.id),
                serde_json::json!(target.inbox_url),
            ],
        )
        .await?;
    }

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_remote_activitypub_target_is_notified() {
        let mut account = crate::models::account::AccountRow::blank();
        account.domain = None;
        assert!(
            !delivers_to(&account),
            "a local account is never delivered to"
        );

        account.domain = Some("remote.example".to_owned());
        account.protocol = crate::models::account::PROTOCOL_ACTIVITYPUB;
        assert!(delivers_to(&account));

        account.protocol = crate::models::account::PROTOCOL_OSTATUS;
        assert!(
            !delivers_to(&account),
            "a non-activitypub remote account is skipped"
        );
    }
}
