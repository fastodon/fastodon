use sqlx::PgPool;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct ExportCounts {
    pub blocks: i64,
    pub bookmarks: i64,
    pub custom_filters: i64,
    pub domain_blocks: i64,
    pub owned_lists: i64,
    pub muting: i64,
    pub storage: i64,
    pub followers: i64,
    pub follows: i64,
    pub statuses: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportSummary {
    pub account_id: i64,
    pub counts: ExportCounts,
}

impl ExportSummary {
    pub async fn load(pool: &PgPool, account_id: i64) -> AppResult<Self> {
        let counts = sqlx::query_as::<_, ExportCounts>(
            "SELECT \
               (SELECT COUNT(*) FROM blocks WHERE account_id = a.id)::bigint AS blocks, \
               (SELECT COUNT(*) FROM bookmarks WHERE account_id = a.id)::bigint AS bookmarks, \
               (SELECT COUNT(*) FROM custom_filters WHERE account_id = a.id)::bigint AS custom_filters, \
               (SELECT COUNT(*) FROM account_domain_blocks WHERE account_id = a.id)::bigint AS domain_blocks, \
               (SELECT COUNT(*) FROM lists WHERE account_id = a.id)::bigint AS owned_lists, \
               (SELECT COUNT(*) FROM mutes WHERE account_id = a.id)::bigint AS muting, \
               COALESCE((SELECT SUM(file_file_size)::bigint FROM media_attachments \
                         WHERE account_id = a.id), 0)::bigint AS storage, \
               GREATEST(COALESCE(s.followers_count, 0), 0)::bigint AS followers, \
               GREATEST(COALESCE(s.following_count, 0), 0)::bigint AS follows, \
               GREATEST(COALESCE(s.statuses_count, 0), 0)::bigint AS statuses \
             FROM accounts a \
             LEFT JOIN account_stats s ON s.account_id = a.id \
             WHERE a.id = $1",
        )
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)?;
        Ok(Self { account_id, counts })
    }

    pub fn total_blocks(&self) -> i64 {
        self.counts.blocks
    }

    pub fn total_bookmarks(&self) -> i64 {
        self.counts.bookmarks
    }

    pub fn total_custom_filters(&self) -> i64 {
        self.counts.custom_filters
    }

    pub fn total_domain_blocks(&self) -> i64 {
        self.counts.domain_blocks
    }

    pub fn total_followers(&self) -> i64 {
        self.counts.followers
    }

    pub fn total_follows(&self) -> i64 {
        self.counts.follows
    }

    pub fn total_lists(&self) -> i64 {
        self.counts.owned_lists
    }

    pub fn total_mutes(&self) -> i64 {
        self.counts.muting
    }

    pub fn total_statuses(&self) -> i64 {
        self.counts.statuses
    }

    pub fn total_storage(&self) -> i64 {
        self.counts.storage
    }
}
