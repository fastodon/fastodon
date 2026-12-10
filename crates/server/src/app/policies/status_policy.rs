use crate::error::{AppError, AppResult};
use crate::models::status::{QuotePolicy, Visibility};
use sqlx::PgPool;

#[derive(Debug, Clone)]
pub struct StatusPolicyFacts {
    pub author_unavailable: bool,
    pub visibility: Visibility,
    pub author_id: i64,
    pub current_account_id: Option<i64>,
    pub current_account_has_domain: bool,
    pub mentions_current: bool,
    pub current_follows_author: bool,
    pub author_blocks_current: bool,
    pub author_domain_blocks_current: bool,
    pub current_blocks_author: bool,
}

impl StatusPolicyFacts {
    pub async fn load(
        pool: &PgPool,
        status_id: i64,
        current_account_id: Option<i64>,
    ) -> AppResult<Self> {
        #[derive(sqlx::FromRow)]
        struct Row {
            author_id: i64,
            visibility: i32,
            suspended_at: Option<chrono::NaiveDateTime>,
        }
        let row = sqlx::query_as::<_, Row>(
            "SELECT statuses.account_id AS author_id, statuses.visibility, accounts.suspended_at \
             FROM statuses JOIN accounts ON accounts.id = statuses.account_id \
             WHERE statuses.id = $1",
        )
        .bind(status_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)?;
        let visibility = Visibility::from_i32(row.visibility)
            .ok_or_else(|| AppError::Validation("Visibility is invalid".to_owned()))?;

        let Some(viewer_id) = current_account_id else {
            return Ok(Self {
                author_unavailable: row.suspended_at.is_some()
                    && row.author_id != crate::models::account::INSTANCE_ACTOR_ID,
                visibility,
                author_id: row.author_id,
                current_account_id: None,
                current_account_has_domain: false,
                mentions_current: false,
                current_follows_author: false,
                author_blocks_current: false,
                author_domain_blocks_current: false,
                current_blocks_author: false,
            });
        };

        let viewer_domain: Option<String> =
            sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
                .bind(viewer_id)
                .fetch_optional(pool)
                .await?
                .flatten();
        let exists = |table: &'static str, left: i64, right: i64| async move {
            let sql = format!(
                "SELECT EXISTS(SELECT 1 FROM {table} WHERE account_id = $1 AND target_account_id = $2)"
            );
            sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(&*sql))
                .bind(left)
                .bind(right)
                .fetch_one(pool)
                .await
        };

        let mentions_current: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM mentions WHERE status_id = $1 AND account_id = $2)",
        )
        .bind(status_id)
        .bind(viewer_id)
        .fetch_one(pool)
        .await?;
        let current_follows_author = exists("follows", viewer_id, row.author_id).await?;
        let author_blocks_current = exists("blocks", row.author_id, viewer_id).await?;
        let current_blocks_author = exists("blocks", viewer_id, row.author_id).await?;
        let author_domain_blocks_current = if let Some(domain) = &viewer_domain {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM account_domain_blocks \
                 WHERE account_id = $1 AND domain = $2)",
            )
            .bind(row.author_id)
            .bind(domain)
            .fetch_one(pool)
            .await?
        } else {
            false
        };

        Ok(Self {
            author_unavailable: row.suspended_at.is_some()
                && row.author_id != crate::models::account::INSTANCE_ACTOR_ID,
            visibility,
            author_id: row.author_id,
            current_account_id: Some(viewer_id),
            current_account_has_domain: viewer_domain.is_some(),
            mentions_current,
            current_follows_author,
            author_blocks_current,
            author_domain_blocks_current,
            current_blocks_author,
        })
    }

    pub fn owned(&self) -> bool {
        self.current_account_id == Some(self.author_id)
    }

    fn requires_mention(&self) -> bool {
        matches!(self.visibility, Visibility::Direct | Visibility::Limited)
    }

    fn is_private(&self) -> bool {
        matches!(self.visibility, Visibility::Private)
    }

    fn mention_exists(&self) -> bool {
        self.current_account_id.is_some() && self.mentions_current
    }

    fn following_author(&self) -> bool {
        self.current_account_id.is_some() && self.current_follows_author
    }

    fn author_blocking(&self) -> bool {
        self.current_account_id.is_some() && self.author_blocks_current
    }

    fn author_blocking_domain(&self) -> bool {
        self.current_account_id.is_some()
            && self.current_account_has_domain
            && self.author_domain_blocks_current
    }

    fn blocking_author(&self) -> bool {
        self.current_account_id.is_some() && self.current_blocks_author
    }

    pub fn show(&self) -> bool {
        if self.author_unavailable {
            return false;
        }

        if self.requires_mention() {
            self.owned() || self.mention_exists()
        } else if self.is_private() {
            self.owned() || self.following_author() || self.mention_exists()
        } else {
            self.current_account_id.is_none()
                || (!self.author_blocking() && !self.author_blocking_domain())
        }
    }

    pub fn quote(&self, quote_policy: QuotePolicy) -> bool {
        self.show() && !self.blocking_author() && quote_policy != QuotePolicy::Denied
    }

    pub fn reblog(&self) -> bool {
        !self.requires_mention()
            && (!self.is_private() || self.owned())
            && self.show()
            && !self.blocking_author()
    }

    pub fn favourite(&self) -> bool {
        self.show() && !self.blocking_author()
    }

    pub fn destroy(&self) -> bool {
        self.owned()
    }
}

#[derive(Debug, Clone)]
pub struct LoadedStatusFilterFacts {
    pub policy: StatusPolicyFacts,
    pub author_silenced: bool,
    pub viewer_domain_blocks_author: bool,
    pub viewer_mutes_author: bool,
}

impl LoadedStatusFilterFacts {
    pub async fn load(
        pool: &PgPool,
        status_id: i64,
        current_account_id: Option<i64>,
    ) -> AppResult<Self> {
        let policy = StatusPolicyFacts::load(pool, status_id, current_account_id).await?;
        let (author_silenced, author_domain): (bool, Option<String>) =
            sqlx::query_as("SELECT silenced_at IS NOT NULL, domain FROM accounts WHERE id = $1")
                .bind(policy.author_id)
                .fetch_one(pool)
                .await?;

        let (viewer_domain_blocks_author, viewer_mutes_author) =
            if let Some(viewer_id) = current_account_id {
                let domain_block = if let Some(domain) = author_domain {
                    sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM account_domain_blocks \
                         WHERE account_id = $1 AND domain = $2)",
                    )
                    .bind(viewer_id)
                    .bind(domain)
                    .fetch_one(pool)
                    .await?
                } else {
                    false
                };
                let mute = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM mutes \
                     WHERE account_id = $1 AND target_account_id = $2)",
                )
                .bind(viewer_id)
                .bind(policy.author_id)
                .fetch_one(pool)
                .await?;
                (domain_block, mute)
            } else {
                (false, false)
            };

        Ok(Self {
            policy,
            author_silenced,
            viewer_domain_blocks_author,
            viewer_mutes_author,
        })
    }

    fn borrowed(&self) -> StatusFilterFacts<'_> {
        StatusFilterFacts {
            policy: &self.policy,
            author_silenced: self.author_silenced,
            viewer_domain_blocks_author: self.viewer_domain_blocks_author,
            viewer_mutes_author: self.viewer_mutes_author,
        }
    }

    pub fn filtered(&self) -> bool {
        self.borrowed().filtered()
    }

    pub fn filter_state_for_quote(&self) -> Option<&'static str> {
        self.borrowed().filter_state_for_quote()
    }
}

#[derive(Debug, Clone)]
pub struct StatusFilterFacts<'a> {
    pub policy: &'a StatusPolicyFacts,
    pub author_silenced: bool,
    pub viewer_domain_blocks_author: bool,
    pub viewer_mutes_author: bool,
}

impl StatusFilterFacts<'_> {
    fn account_present(&self) -> bool {
        self.policy.current_account_id.is_some()
    }

    fn is_author(&self) -> bool {
        self.policy.owned()
    }

    fn blocked_by_policy(&self) -> bool {
        !self.policy.show()
    }

    fn blocking_account(&self) -> bool {
        self.policy.current_blocks_author
    }

    fn muting_account(&self) -> bool {
        self.viewer_mutes_author
    }

    fn blocking_domain(&self) -> bool {
        self.viewer_domain_blocks_author
    }

    fn account_following_author(&self) -> bool {
        self.account_present() && self.policy.current_follows_author
    }

    fn silenced_account(&self) -> bool {
        self.author_silenced && !self.account_following_author()
    }

    pub fn filtered(&self) -> bool {
        if self.is_author() {
            return false;
        }

        self.blocked_by_policy()
            || (self.account_present()
                && (self.blocking_account() || self.blocking_domain() || self.muting_account()))
            || self.silenced_account()
    }

    pub fn filter_state_for_quote(&self) -> Option<&'static str> {
        if self.is_author() {
            None
        } else if self.blocked_by_policy() {
            Some("unauthorized")
        } else if self.account_present() && self.blocking_domain() {
            Some("blocked_domain")
        } else if self.account_present() && self.blocking_account() {
            Some("blocked_account")
        } else if self.account_present() && self.muting_account() {
            Some("muted_account")
        } else {
            None
        }
    }
}

pub fn poll_vote(
    show: &StatusPolicyFacts,
    viewer_blocks_poll_account: bool,
    poll_account_blocks_viewer: bool,
) -> bool {
    show.show() && !viewer_blocks_poll_account && !poll_account_blocks_viewer
}

pub async fn poll_vote_db(pool: &PgPool, poll_id: i64, current_account_id: i64) -> AppResult<bool> {
    let (status_id, poll_account_id): (i64, i64) =
        sqlx::query_as("SELECT status_id, account_id FROM polls WHERE id = $1")
            .bind(poll_id)
            .fetch_optional(pool)
            .await?
            .ok_or(AppError::NotFound)?;
    let show = StatusPolicyFacts::load(pool, status_id, Some(current_account_id)).await?;
    let viewer_blocks: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM blocks WHERE account_id = $1 AND target_account_id = $2)",
    )
    .bind(current_account_id)
    .bind(poll_account_id)
    .fetch_one(pool)
    .await?;
    let author_blocks: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM blocks WHERE account_id = $1 AND target_account_id = $2)",
    )
    .bind(poll_account_id)
    .bind(current_account_id)
    .fetch_one(pool)
    .await?;
    Ok(poll_vote(&show, viewer_blocks, author_blocks))
}

/// `MediaAttachmentPolicy#download?`; `on_hold` is `MediaAttachment#on_hold?`.
pub fn media_attachment_download(
    on_hold: bool,
    can_manage_reports: bool,
    status_present: bool,
    show: &StatusPolicyFacts,
) -> bool {
    (on_hold && can_manage_reports) || (status_present && show.show())
}

pub async fn media_attachment_download_db(
    pool: &PgPool,
    attachment_id: i64,
    current_account_id: Option<i64>,
    can_manage_reports: bool,
) -> AppResult<bool> {
    let (discarded, suspended, status_id): (bool, bool, Option<i64>) = sqlx::query_as(
        "SELECT media_attachments.status_id IS NOT NULL \
                    AND (statuses.id IS NULL OR statuses.deleted_at IS NOT NULL), \
                COALESCE(accounts.suspended_at IS NOT NULL, FALSE), \
                media_attachments.status_id \
         FROM media_attachments \
         LEFT JOIN statuses ON statuses.id = media_attachments.status_id \
         LEFT JOIN accounts ON accounts.id = media_attachments.account_id \
         WHERE media_attachments.id = $1",
    )
    .bind(attachment_id)
    .fetch_optional(pool)
    .await?
    .ok_or(AppError::NotFound)?;

    // `(record.on_hold? && role.can?(:manage_reports)) || show_status?`
    if (discarded || suspended) && can_manage_reports {
        return Ok(true);
    }
    // A discarded status is outside `Status`'s default scope, so `record.status` is nil.
    if discarded {
        return Ok(false);
    }
    let Some(status_id) = status_id else {
        return Ok(false);
    };
    Ok(StatusPolicyFacts::load(pool, status_id, current_account_id)
        .await?
        .show())
}

#[derive(Debug, Clone)]
pub struct CollectionPolicy {
    pub current_account_id: Option<i64>,
    pub owner_id: i64,
    /// The owner's `unavailable?`: deleted or suspended.
    pub owner_unavailable: bool,
    pub owner_blocks_viewer: bool,
    pub user_signed_in: bool,
}

impl CollectionPolicy {
    pub async fn load(
        pool: &PgPool,
        collection_id: i64,
        current_account_id: Option<i64>,
        user_signed_in: bool,
    ) -> AppResult<Self> {
        let (owner_id, owner_unavailable): (i64, bool) = sqlx::query_as(
            "SELECT accounts.id, accounts.id <> $2 AND (accounts.requested_deletion_at IS NOT NULL \
                 OR accounts.suspended_at IS NOT NULL) \
             FROM collections INNER JOIN accounts ON accounts.id = collections.account_id \
             WHERE collections.id = $1",
        )
        .bind(collection_id)
        .bind(crate::models::account::INSTANCE_ACTOR_ID)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)?;
        let owner_blocks_viewer = if let Some(viewer_id) = current_account_id {
            let viewer_domain: Option<String> =
                sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
                    .bind(viewer_id)
                    .fetch_optional(pool)
                    .await?
                    .flatten();
            let blocks: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM blocks \
                 WHERE account_id = $1 AND target_account_id = $2)",
            )
            .bind(owner_id)
            .bind(viewer_id)
            .fetch_one(pool)
            .await?;
            if blocks {
                true
            } else if let Some(domain) = viewer_domain {
                sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM account_domain_blocks \
                     WHERE account_id = $1 AND domain = $2)",
                )
                .bind(owner_id)
                .bind(domain)
                .fetch_one(pool)
                .await?
            } else {
                false
            }
        } else {
            false
        };
        Ok(Self {
            current_account_id,
            owner_id,
            owner_unavailable,
            owner_blocks_viewer,
            user_signed_in,
        })
    }

    pub fn index(&self) -> bool {
        true
    }

    pub fn show(&self) -> bool {
        if self.owner_unavailable {
            return false;
        }
        self.current_account_id.is_none() || !self.owner_blocks_viewer
    }

    pub fn create(&self) -> bool {
        self.user_signed_in
    }

    pub fn owner(&self) -> bool {
        self.current_account_id == Some(self.owner_id)
    }
}

pub fn collection_item_revoke(
    featured_account_id: Option<i64>,
    current_account_id: Option<i64>,
) -> bool {
    featured_account_id.is_some() && featured_account_id == current_account_id
}

pub async fn collection_item_revoke_db(
    pool: &PgPool,
    collection_item_id: i64,
    current_account_id: Option<i64>,
) -> AppResult<bool> {
    let featured_account_id: Option<i64> =
        sqlx::query_scalar("SELECT account_id FROM collection_items WHERE id = $1")
            .bind(collection_item_id)
            .fetch_optional(pool)
            .await?
            .ok_or(AppError::NotFound)?;
    Ok(collection_item_revoke(
        featured_account_id,
        current_account_id,
    ))
}

#[derive(Debug, Clone)]
pub struct AccountRelationshipPolicy {
    pub current_account_id: Option<i64>,
    pub record_id: i64,
    pub featureable_by: bool,
    pub viewer_blocks_record: bool,
    pub record_blocks_viewer: bool,
    pub record_blocks_or_domain_blocks_viewer: bool,
}

impl AccountRelationshipPolicy {
    pub async fn load(
        pool: &PgPool,
        record_id: i64,
        current_account_id: Option<i64>,
    ) -> AppResult<Self> {
        let record = crate::models::account::find(pool, record_id).await?;
        let Some(viewer_id) = current_account_id else {
            return Ok(Self {
                current_account_id: None,
                record_id,
                featureable_by: false,
                viewer_blocks_record: false,
                record_blocks_viewer: false,
                record_blocks_or_domain_blocks_viewer: false,
            });
        };
        let viewer_domain: Option<String> =
            sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
                .bind(viewer_id)
                .fetch_optional(pool)
                .await?
                .flatten();
        let relation = |left: i64, right: i64| async move {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM blocks \
                 WHERE account_id = $1 AND target_account_id = $2)",
            )
            .bind(left)
            .bind(right)
            .fetch_one(pool)
            .await
        };
        let viewer_blocks_record = relation(viewer_id, record_id).await?;
        let record_blocks_viewer = relation(record_id, viewer_id).await?;
        let domain_blocks = if let Some(domain) = viewer_domain {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM account_domain_blocks \
                 WHERE account_id = $1 AND domain = $2)",
            )
            .bind(record_id)
            .bind(domain)
            .fetch_one(pool)
            .await?
        } else {
            false
        };

        Ok(Self {
            current_account_id: Some(viewer_id),
            record_id,
            featureable_by: record.featureable_by_db(pool, Some(viewer_id)).await?,
            viewer_blocks_record,
            record_blocks_viewer,
            record_blocks_or_domain_blocks_viewer: record_blocks_viewer || domain_blocks,
        })
    }

    pub fn feature(&self) -> bool {
        self.featureable_by && !self.viewer_blocks_record && !self.record_blocks_viewer
    }

    pub fn index_collections(&self) -> bool {
        self.current_account_id.is_none() || !self.record_blocks_or_domain_blocks_viewer
    }

    pub fn index_featured_in_collections(&self) -> bool {
        self.current_account_id == Some(self.record_id)
    }
}
