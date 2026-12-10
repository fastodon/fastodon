//! `Form::RelayPreferencesBatch`: the relays a user opts in to from the relay preferences page.

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::PayloadContext;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::relay_preference;

/// `relay_ids=`: blanks and the check boxes' unchecked value `0` are dropped. Anything else that
/// is not an id cannot match a relay and is dropped too.
pub fn relay_ids<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<i64> {
    values
        .into_iter()
        .filter(|value| !crate::vendor::ruby_string::is_blank(value) && *value != "0")
        .filter_map(|value| value.parse().ok())
        .collect()
}

pub struct Batch<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub renderer: &'a Renderer,
    pub payload_context: &'a PayloadContext<'a>,
    pub current_account: &'a AccountRow,
}

impl Batch<'_> {
    /// `#save`. Opting out of a relay blocks its actor and opting back in unblocks it; relays opted
    /// in to for the first time only get a preference row.
    pub async fn save(&mut self, relay_ids: &[i64]) -> AppResult<()> {
        let account_id = self.current_account.id;

        for preference in
            relay_preference::with_relay_actor(self.pool, account_id, true, relay_ids, false)
                .await?
        {
            let relay_account = account::find(self.pool, preference.relay_account_id).await?;
            crate::app::services::block_service::call(
                self.pool,
                self.redis,
                self.current_account,
                &relay_account,
                self.renderer,
                self.payload_context,
                None,
            )
            .await?;
            relay_preference::set_enabled(self.pool, preference.id, false).await?;
        }

        for preference in
            relay_preference::with_relay_actor(self.pool, account_id, false, relay_ids, true)
                .await?
        {
            let relay_account = account::find(self.pool, preference.relay_account_id).await?;
            let renderer = self.renderer;
            let current_account = self.current_account;
            crate::app::services::unblock_service::call(
                self.pool,
                self.redis,
                current_account,
                &relay_account,
                |block| {
                    crate::app::serializers::ap_hydrate::relation_payload(
                        &renderer.ctx,
                        current_account,
                        &relay_account,
                        block.id,
                        block.uri.clone(),
                        crate::app::serializers::ap_serializer::undo_block,
                    )
                },
            )
            .await?;
            relay_preference::set_enabled(self.pool, preference.id, true).await?;
        }

        relay_preference::upsert_enabled(self.pool, account_id, relay_ids).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blanks_unchecked_values_and_non_ids_are_dropped() {
        assert_eq!(relay_ids(["0", "4", "", " ", "12", "x"]), vec![4, 12]);
        assert!(relay_ids(["0", "0"]).is_empty());
    }
}
