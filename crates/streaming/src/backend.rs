use crate::channels::{can_view_all_feeds, ChannelBackend, FeedAccess, FeedKind};
use crate::database::Database;
use crate::errors::StreamingError;
use crate::queries;

pub struct PostgresBackend<'a> {
    database: &'a Database,
}

impl<'a> PostgresBackend<'a> {
    pub fn new(database: &'a Database) -> Self {
        Self { database }
    }
}

impl ChannelBackend for PostgresBackend<'_> {
    async fn feed_access(&self, kind: FeedKind, permissions: u64) -> Result<FeedAccess, String> {
        if can_view_all_feeds(permissions) {
            return Ok(FeedAccess::default());
        }

        let mut conn = self
            .database
            .acquire()
            .await
            .map_err(|err| err.detail().to_string())?;
        queries::feed_access_settings(&mut *conn, kind)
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

        let mut conn = self.database.acquire().await?;
        queries::authorize_list_access(&mut *conn, list_id, account_id).await
    }
}
