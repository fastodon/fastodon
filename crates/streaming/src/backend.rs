use deadpool_postgres::GenericClient;

use crate::channels::{can_view_all_feeds, ChannelBackend, FeedAccess, FeedKind};
use crate::errors::StreamingError;
use crate::queries;

pub struct PostgresBackend<'a, C: GenericClient> {
    client: &'a C,
}

impl<'a, C: GenericClient> PostgresBackend<'a, C> {
    pub fn new(client: &'a C) -> Self {
        Self { client }
    }
}

impl<C: GenericClient> ChannelBackend for PostgresBackend<'_, C> {
    async fn feed_access(&self, kind: FeedKind, permissions: u64) -> Result<FeedAccess, String> {
        if can_view_all_feeds(permissions) {
            return Ok(FeedAccess::default());
        }

        queries::feed_access_settings(self.client, kind)
            .await
            .map_err(|err| err.detail().to_string())
    }

    async fn authorize_list_access(
        &self,
        list_id: &str,
        account_id: &str,
    ) -> Result<(), StreamingError> {
        let list_id: i64 = list_id
            .trim()
            .parse()
            .map_err(|_| StreamingError::Authentication("List not found".to_string()))?;
        let account_id: i64 = account_id
            .parse()
            .map_err(|_| StreamingError::Authentication("List not found".to_string()))?;

        queries::authorize_list_access(self.client, list_id, account_id).await
    }
}
