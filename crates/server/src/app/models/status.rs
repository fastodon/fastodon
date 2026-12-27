use crate::app::lib::interaction_policy::InteractionPolicy;
use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const MEDIA_ATTACHMENTS_LIMIT: usize = 4;

pub const REAL_TIME_WINDOW: i64 = 21_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Unlisted,
    Private,
    Direct,
    Limited,
}

impl Visibility {
    pub const ALL: [Visibility; 5] = [
        Self::Public,
        Self::Unlisted,
        Self::Private,
        Self::Direct,
        Self::Limited,
    ];

    pub fn as_i32(self) -> i32 {
        match self {
            Self::Public => 0,
            Self::Unlisted => 1,
            Self::Private => 2,
            Self::Direct => 3,
            Self::Limited => 4,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_i32() == value)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Unlisted => "unlisted",
            Self::Private => "private",
            Self::Direct => "direct",
            Self::Limited => "limited",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.name() == name)
    }

    pub fn is_distributable(self) -> bool {
        matches!(self, Self::Public | Self::Unlisted)
    }

    pub fn is_hidden(self) -> bool {
        !self.is_distributable()
    }

    pub fn selectable() -> Vec<&'static str> {
        Self::ALL
            .into_iter()
            .filter(|v| !matches!(v, Self::Direct | Self::Limited))
            .map(Visibility::name)
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub id: Option<i64>,
    pub account_id: Option<i64>,
    pub in_reply_to_id: Option<i64>,

    pub reply_column: Option<bool>,
    pub reblog_of_id: Option<i64>,
    pub uri: Option<String>,

    pub local_column: Option<bool>,
    pub visibility: Option<Visibility>,
    pub sensitive: bool,
    pub quote_approval_policy: i64,

    pub destroyed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Delete,
    Share,
    Post,
}

impl Verb {
    pub fn name(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Share => "share",
            Self::Post => "post",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectType {
    Comment,
    Note,
}

impl ObjectType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Comment => "comment",
            Self::Note => "note",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotePolicy {
    Automatic,
    Manual,
    Unknown,
    Denied,
}

impl QuotePolicy {
    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Manual => "manual",
            Self::Unknown => "unknown",
            Self::Denied => "denied",
        }
    }
}

impl Status {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        #[derive(sqlx::FromRow)]
        struct Row {
            id: i64,
            account_id: i64,
            in_reply_to_id: Option<i64>,
            reply: bool,
            reblog_of_id: Option<i64>,
            uri: Option<String>,
            local: Option<bool>,
            visibility: i32,
            sensitive: bool,
            quote_approval_policy: i32,
        }

        let row = sqlx::query_as::<_, Row>(
            "SELECT id, account_id, in_reply_to_id, reply, reblog_of_id, uri, local, \
                    visibility, sensitive, quote_approval_policy \
             FROM statuses WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)?;

        Ok(Self {
            id: Some(row.id),
            account_id: Some(row.account_id),
            in_reply_to_id: row.in_reply_to_id,
            reply_column: Some(row.reply),
            reblog_of_id: row.reblog_of_id,
            uri: row.uri,
            local_column: row.local,
            visibility: Visibility::from_i32(row.visibility),
            sensitive: row.sensitive,
            quote_approval_policy: i64::from(row.quote_approval_policy),
            destroyed: false,
        })
    }

    pub fn is_reply(&self) -> bool {
        self.in_reply_to_id.is_some() || self.reply_column.unwrap_or(false)
    }

    pub fn is_local(&self) -> bool {
        self.local_column.unwrap_or(false) || self.uri.is_none()
    }

    pub fn is_reblog(&self) -> bool {
        self.reblog_of_id.is_some()
    }

    pub fn verb(&self) -> Verb {
        if self.destroyed {
            Verb::Delete
        } else if self.is_reblog() {
            Verb::Share
        } else {
            Verb::Post
        }
    }

    pub fn object_type(&self) -> ObjectType {
        if self.is_reply() {
            ObjectType::Comment
        } else {
            ObjectType::Note
        }
    }

    pub fn within_realtime_window(&self, created_at: i64, now: i64) -> bool {
        created_at >= now - REAL_TIME_WINDOW
    }

    pub fn is_distributable(&self) -> bool {
        self.visibility.is_some_and(Visibility::is_distributable)
    }

    pub fn is_hidden(&self) -> bool {
        !self.is_distributable()
    }

    pub fn set_visibility(&mut self, reblog_visibility: Option<Visibility>, account_locked: bool) {
        if self.visibility.is_some() {
            return;
        }

        if self.is_reblog() {
            self.visibility = reblog_visibility;
        }

        if self.visibility.is_none() {
            self.visibility = Some(if account_locked {
                Visibility::Private
            } else {
                Visibility::Public
            });
        }
    }

    pub fn is_visibility_valid(&self) -> bool {
        !self.is_reblog()
            || !matches!(
                self.visibility,
                Some(Visibility::Direct) | Some(Visibility::Limited)
            )
    }

    pub fn quote_policy_for_account(
        &self,
        other_account_id: Option<i64>,
        other_follows_author: bool,
        author_follows_other: bool,
    ) -> QuotePolicy {
        let Some(other_account_id) = other_account_id else {
            return QuotePolicy::Denied;
        };

        if self.visibility == Some(Visibility::Direct) || self.is_reblog() {
            return QuotePolicy::Denied;
        }

        if self.account_id == Some(other_account_id) {
            return QuotePolicy::Automatic;
        }

        let policy = InteractionPolicy::from_i64(self.quote_approval_policy);
        let automatic = policy.automatic();
        let manual = policy.manual();

        if automatic.public()
            || (automatic.followers() && other_follows_author)
            || (automatic.following() && author_follows_other)
        {
            return QuotePolicy::Automatic;
        }

        if manual.public()
            || (manual.followers() && other_follows_author)
            || (manual.following() && author_follows_other)
        {
            return QuotePolicy::Manual;
        }

        if automatic.unsupported_policy() || manual.unsupported_policy() {
            return QuotePolicy::Unknown;
        }

        QuotePolicy::Denied
    }

    pub async fn quote_policy_for_account_db(
        &self,
        pool: &PgPool,
        other_account_id: Option<i64>,
    ) -> AppResult<QuotePolicy> {
        let Some(other_id) = other_account_id else {
            return Ok(QuotePolicy::Denied);
        };
        let Some(author_id) = self.account_id else {
            return Ok(self.quote_policy_for_account(Some(other_id), false, false));
        };

        let other_follows_author =
            crate::models::account::relationship_exists(pool, "follows", other_id, author_id)
                .await?;
        let author_follows_other =
            crate::models::account::relationship_exists(pool, "follows", author_id, other_id)
                .await?;

        Ok(self.quote_policy_for_account(
            Some(other_id),
            other_follows_author,
            author_follows_other,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distributable_is_public_or_unlisted() {
        assert!(Visibility::Public.is_distributable());
        assert!(Visibility::Unlisted.is_distributable());
        assert!(!Visibility::Private.is_distributable());
        assert!(!Visibility::Direct.is_distributable());
        assert!(!Visibility::Limited.is_distributable());

        for visibility in Visibility::ALL {
            assert_eq!(visibility.is_hidden(), !visibility.is_distributable());
        }
    }

    #[test]
    fn selectable_excludes_direct_and_limited() {
        assert_eq!(Visibility::selectable(), ["public", "unlisted", "private"]);
    }

    #[test]
    fn the_reply_and_local_columns_are_fallbacks() {
        let mut subject = Status::default();

        assert!(!subject.is_reply());
        subject.reply_column = Some(true);
        assert!(subject.is_reply(), "the column alone makes it a reply");

        subject = Status {
            uri: Some("https://remote.example/s/1".into()),
            ..Status::default()
        };
        assert!(!subject.is_local(), "a URI makes it remote");
        subject.local_column = Some(true);
        assert!(subject.is_local(), "the column overrides the URI");

        assert!(Status::default().is_local());
    }

    #[test]
    fn verb_prefers_destruction() {
        let mut subject = Status {
            reblog_of_id: Some(1),
            ..Status::default()
        };
        assert_eq!(subject.verb(), Verb::Share);

        subject.destroyed = true;
        assert_eq!(subject.verb(), Verb::Delete);

        assert_eq!(Status::default().verb(), Verb::Post);
    }

    #[test]
    fn a_reblog_inherits_its_targets_visibility() {
        let mut subject = Status {
            reblog_of_id: Some(1),
            ..Status::default()
        };
        subject.set_visibility(Some(Visibility::Unlisted), false);
        assert_eq!(subject.visibility, Some(Visibility::Unlisted));

        let mut direct = Status {
            reblog_of_id: Some(1),
            ..Status::default()
        };
        direct.set_visibility(Some(Visibility::Direct), false);
        assert_eq!(direct.visibility, Some(Visibility::Direct));
        assert!(!direct.is_visibility_valid());
    }

    #[test]
    fn a_locked_account_defaults_to_private() {
        let mut unlocked = Status::default();
        unlocked.set_visibility(None, false);
        assert_eq!(unlocked.visibility, Some(Visibility::Public));

        let mut locked = Status::default();
        locked.set_visibility(None, true);
        assert_eq!(locked.visibility, Some(Visibility::Private));
    }

    #[test]
    fn an_explicit_visibility_is_never_overridden() {
        let mut subject = Status {
            visibility: Some(Visibility::Private),
            reblog_of_id: Some(1),
            ..Status::default()
        };
        subject.set_visibility(Some(Visibility::Public), false);
        assert_eq!(subject.visibility, Some(Visibility::Private));
    }

    fn quotable(policy: i64, visibility: Visibility) -> Status {
        Status {
            account_id: Some(1),
            visibility: Some(visibility),
            quote_approval_policy: policy,
            ..Status::default()
        }
    }

    #[test]
    fn the_author_may_always_quote_themselves() {
        let subject = quotable(0, Visibility::Public);

        assert_eq!(
            subject.quote_policy_for_account(Some(1), false, false),
            QuotePolicy::Automatic
        );
        assert_eq!(
            subject.quote_policy_for_account(Some(2), false, false),
            QuotePolicy::Denied
        );
    }

    #[test]
    fn direct_denies_but_limited_does_not() {
        const PUBLIC_AUTOMATIC: i64 = 2 << 16;

        assert_eq!(
            quotable(PUBLIC_AUTOMATIC, Visibility::Direct).quote_policy_for_account(
                Some(2),
                false,
                false
            ),
            QuotePolicy::Denied
        );
        assert_eq!(
            quotable(PUBLIC_AUTOMATIC, Visibility::Limited).quote_policy_for_account(
                Some(2),
                false,
                false
            ),
            QuotePolicy::Automatic
        );
    }

    #[test]
    fn a_signed_out_viewer_is_denied() {
        const PUBLIC_AUTOMATIC: i64 = 2 << 16;

        assert_eq!(
            quotable(PUBLIC_AUTOMATIC, Visibility::Public)
                .quote_policy_for_account(None, false, false),
            QuotePolicy::Denied
        );
    }

    #[test]
    fn an_unsupported_flag_reports_unknown_rather_than_denied() {
        const UNSUPPORTED_AUTOMATIC: i64 = 1 << 16;

        assert_eq!(
            quotable(UNSUPPORTED_AUTOMATIC, Visibility::Public).quote_policy_for_account(
                Some(2),
                false,
                false
            ),
            QuotePolicy::Unknown
        );

        assert_eq!(
            quotable(0, Visibility::Public).quote_policy_for_account(Some(2), false, false),
            QuotePolicy::Denied
        );
    }

    #[test]
    fn automatic_beats_manual_and_follows_are_consulted() {
        const FOLLOWERS: i64 = 4;

        let manual_followers = quotable(FOLLOWERS, Visibility::Public);
        assert_eq!(
            manual_followers.quote_policy_for_account(Some(2), true, false),
            QuotePolicy::Manual
        );
        assert_eq!(
            manual_followers.quote_policy_for_account(Some(2), false, false),
            QuotePolicy::Denied
        );

        let automatic_followers = quotable(FOLLOWERS << 16, Visibility::Public);
        assert_eq!(
            automatic_followers.quote_policy_for_account(Some(2), true, false),
            QuotePolicy::Automatic
        );
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct StatusRow {
    pub id: i64,
    pub account_id: i64,
    pub application_id: Option<i64>,
    pub conversation_id: Option<i64>,
    pub created_at: NaiveDateTime,
    pub deleted_at: Option<NaiveDateTime>,
    pub edited_at: Option<NaiveDateTime>,
    pub in_reply_to_account_id: Option<i64>,
    pub in_reply_to_id: Option<i64>,
    pub language: Option<String>,
    pub local: Option<bool>,

    pub ordered_media_attachment_ids: Option<Vec<i64>>,
    pub poll_id: Option<i64>,
    pub quote_approval_policy: i32,
    pub reblog_of_id: Option<i64>,
    pub reply: bool,
    pub sensitive: bool,
    pub spoiler_text: String,
    pub text: String,
    pub trendable: Option<bool>,
    pub updated_at: NaiveDateTime,
    pub uri: Option<String>,
    pub url: Option<String>,
    pub visibility: i32,
}

pub const COLUMNS: &str = "id, account_id, application_id, conversation_id, created_at, \
     deleted_at, edited_at, in_reply_to_account_id, in_reply_to_id, language, local, \
     ordered_media_attachment_ids, poll_id, quote_approval_policy, reblog_of_id, reply, \
     sensitive, spoiler_text, text, trendable, updated_at, uri, url, visibility";

pub const QUALIFIED_COLUMNS: &str = "statuses.id, statuses.account_id, statuses.application_id, \
     statuses.conversation_id, statuses.created_at, statuses.deleted_at, statuses.edited_at, \
     statuses.in_reply_to_account_id, statuses.in_reply_to_id, statuses.language, statuses.local, \
     statuses.ordered_media_attachment_ids, statuses.poll_id, statuses.quote_approval_policy, \
     statuses.reblog_of_id, statuses.reply, statuses.sensitive, statuses.spoiler_text, statuses.text, \
     statuses.trendable, statuses.updated_at, statuses.uri, statuses.url, statuses.visibility";

impl StatusRow {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        Self::find_by_id(pool, id).await?.ok_or(AppError::NotFound)
    }

    /// `after_create_commit :trigger_create_webhooks`.
    pub async fn trigger_create_webhooks(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        self.trigger_webhook(redis, "status.created").await
    }

    /// `after_update_commit :trigger_update_webhooks`.
    pub async fn trigger_update_webhooks(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        self.trigger_webhook(redis, "status.updated").await
    }

    async fn trigger_webhook(&self, redis: &mut ConnectionManager, event: &str) -> AppResult<()> {
        if self.is_local() {
            crate::app::workers::perform_async(
                redis,
                crate::app::workers::trigger_webhook(),
                vec![event.into(), "Status".into(), self.id.into()],
            )
            .await?;
        }
        Ok(())
    }

    pub async fn find_by_id(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        crate::models::application_record::find_by_id(pool, "statuses", COLUMNS, id).await
    }

    /// `Status.find_by(id:)` under `default_scope { kept }`: a discarded status is not found.
    pub async fn find_kept(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        Ok(Self::find_by_id(pool, id)
            .await?
            .filter(|status| status.deleted_at.is_none()))
    }

    /// `Status.find_by(uri:, account_id:)` under `default_scope { recent.kept }`.
    pub async fn find_kept_by_uri(
        pool: &PgPool,
        uri: &str,
        account_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM statuses WHERE deleted_at IS NULL AND uri = $1 AND account_id = $2 \
             ORDER BY id DESC LIMIT 1"
        )))
        .bind(uri)
        .bind(account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_many(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Self>> {
        Self::find_in_order(pool, ids)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or(AppError::NotFound)
    }

    pub async fn find_by_ids(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Self>> {
        Ok(Self::find_in_order(pool, ids)
            .await?
            .into_iter()
            .flatten()
            .collect())
    }

    pub async fn find_in_order(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Option<Self>>> {
        crate::models::application_record::find_in_order(
            pool,
            "statuses",
            COLUMNS,
            ids,
            |row: &Self| row.id,
        )
        .await
    }

    pub async fn set_trendable(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        trendable: bool,
    ) -> AppResult<Self> {
        let status = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE statuses SET trendable = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(trendable)
        .fetch_one(pool)
        .await?;
        status.trigger_update_webhooks(redis).await?;
        Ok(status)
    }

    pub async fn should_fetch_replies(
        &self,
        pool: &PgPool,
        now: chrono::DateTime<chrono::Utc>,
    ) -> AppResult<bool> {
        let fetched_replies_at: Option<NaiveDateTime> =
            sqlx::query_scalar("SELECT fetched_replies_at FROM statuses WHERE id=$1")
                .bind(self.id)
                .fetch_one(pool)
                .await?;
        Ok(
            super::concerns::status::fetch_replies_concern::should_fetch_replies(
                self.local.unwrap_or(false) || self.uri.is_none(),
                self.visibility,
                self.created_at,
                fetched_replies_at,
                now,
            ),
        )
    }

    pub fn decision(&self) -> Status {
        Status {
            id: Some(self.id),
            account_id: Some(self.account_id),
            in_reply_to_id: self.in_reply_to_id,
            reply_column: Some(self.reply),
            reblog_of_id: self.reblog_of_id,
            uri: self.uri.clone(),
            local_column: self.local,
            visibility: Visibility::from_i32(self.visibility),
            sensitive: self.sensitive,
            quote_approval_policy: i64::from(self.quote_approval_policy),
            destroyed: false,
        }
    }

    pub fn proper_id(&self) -> i64 {
        self.reblog_of_id.unwrap_or(self.id)
    }

    pub async fn trend(
        &self,
        pool: &PgPool,
    ) -> AppResult<Option<super::status_trend::StatusTrend>> {
        super::status_trend::StatusTrend::find_by_status(pool, self.id).await
    }

    pub fn is_distributable(&self) -> bool {
        self.decision().is_distributable()
    }

    pub fn is_hidden(&self) -> bool {
        !self.is_distributable()
    }

    pub fn is_local(&self) -> bool {
        self.decision().is_local()
    }

    /// `discard_with_reblogs`, with the `update_attribute` callbacks: `update_index` and
    /// `after_update_commit :trigger_update_webhooks`.
    pub async fn discard_with_reblogs(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        let discard_time = chrono::Utc::now().naive_utc();
        if self.reblog_of_id.is_none() {
            sqlx::query(
                "UPDATE statuses SET deleted_at = $2 \
                 WHERE reblog_of_id = $1 AND (deleted_at IS NULL OR deleted_at = $3)",
            )
            .bind(self.id)
            .bind(discard_time)
            .bind(self.deleted_at)
            .execute(pool)
            .await?;
        }
        sqlx::query("UPDATE statuses SET deleted_at = $2, updated_at = $2 WHERE id = $1")
            .bind(self.id)
            .bind(discard_time)
            .execute(pool)
            .await?;
        self.deleted_at = Some(discard_time);
        self.updated_at = discard_time;
        crate::models::concerns::status::search_concern::queue_indexes(redis, self.proper_id())
            .await?;
        self.trigger_update_webhooks(redis).await
    }

    pub async fn destroy(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<()> {
        let author = super::account::find(pool, self.account_id).await?;
        self.destroy_with(pool, redis, author.is_local()).await
    }

    pub async fn destroy_with(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        author_local: bool,
    ) -> AppResult<()> {
        unlink_from_conversations(
            pool,
            redis,
            self.id,
            self.account_id,
            Visibility::from_i32(self.visibility),
            author_local,
        )
        .await?;

        sqlx::query(
            "DELETE FROM notifications WHERE activity_type = 'Status' AND activity_id = $1",
        )
        .bind(self.id)
        .execute(pool)
        .await?;
        for notification in
            super::notification::NotificationRow::of_status_dependents(pool, self.id).await?
        {
            notification.destroy(pool).await?;
        }
        if let Some(quote) = super::quote::Quote::find_by_status(pool, self.id).await? {
            quote.destroy(pool).await?;
        }

        let Some(deleted) = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "DELETE FROM statuses WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_optional(pool)
        .await?
        else {
            return Ok(());
        };

        let caches = counter_caches(&deleted.decision());
        if caches.account_statuses {
            super::account::decrement_count(
                pool,
                deleted.account_id,
                super::account::CounterKey::StatusesCount,
            )
            .await?;
        }
        if caches.reblog_reblogs {
            if let Some(reblog_of_id) = deleted.reblog_of_id {
                let local = status_is_local(pool, reblog_of_id).await?;
                super::status_stat::decrement_count(pool, reblog_of_id, local, Counter::Reblogs)
                    .await?;
            }
        }
        if caches.thread_replies {
            if let Some(thread_id) = deleted.in_reply_to_id {
                let local = status_is_local(pool, thread_id).await?;
                super::status_stat::decrement_count(pool, thread_id, local, Counter::Replies)
                    .await?;
            }
        }
        super::concerns::status::search_concern::queue_indexes(redis, deleted.proper_id()).await?;
        Ok(())
    }

    pub fn emojifiable_text(&self, poll_options: &[String]) -> String {
        let mut fields = vec![self.spoiler_text.clone(), self.text.clone()];
        fields.extend(poll_options.iter().cloned());
        fields.join(" ")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct StatusStat {
    pub replies_count: i64,
    pub reblogs_count: i64,
    pub favourites_count: i64,
    pub quotes_count: i64,
    pub untrusted_reblogs_count: Option<i64>,
    pub untrusted_favourites_count: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    Replies,
    Reblogs,
    Favourites,
    Quotes,
}

impl Counter {
    pub fn column(self) -> &'static str {
        match self {
            Self::Replies => "replies_count",
            Self::Reblogs => "reblogs_count",
            Self::Favourites => "favourites_count",
            Self::Quotes => "quotes_count",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CounterUpdate {
    pub counter: Counter,
    pub value: i64,

    pub untrusted: Option<i64>,
}

impl StatusStat {
    fn get(&self, counter: Counter) -> i64 {
        match counter {
            Counter::Replies => self.replies_count,
            Counter::Reblogs => self.reblogs_count,
            Counter::Favourites => self.favourites_count,
            Counter::Quotes => self.quotes_count,
        }
        .max(0)
    }

    fn untrusted(&self, counter: Counter, local: bool) -> Option<i64> {
        if local {
            return None;
        }
        match counter {
            Counter::Reblogs => self.untrusted_reblogs_count,
            Counter::Favourites => self.untrusted_favourites_count,
            _ => None,
        }
    }

    pub fn increment(&self, counter: Counter, local: bool) -> CounterUpdate {
        match self.untrusted(counter, local) {
            Some(untrusted) => CounterUpdate {
                counter,
                value: self.get(counter) + 1,
                untrusted: Some(untrusted + 1),
            },
            None => CounterUpdate {
                counter,
                value: self.get(counter) + 1,
                untrusted: None,
            },
        }
    }

    pub fn decrement(&self, counter: Counter, local: bool) -> CounterUpdate {
        match self.untrusted(counter, local) {
            Some(untrusted) => CounterUpdate {
                counter,
                value: (self.get(counter) - 1).max(0),
                untrusted: Some((untrusted - 1).max(0)),
            },
            None => CounterUpdate {
                counter,
                value: (self.get(counter) - 1).max(0),
                untrusted: None,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadFacts {
    pub id: i64,
    pub account_id: i64,

    pub in_reply_to_account_id: Option<i64>,

    pub is_reply: bool,
    pub conversation_id: Option<i64>,

    pub reblog_of_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationAssignment {
    pub thread_id: Option<i64>,
    pub reply: bool,
    pub in_reply_to_account_id: Option<i64>,
    pub conversation_id: Option<i64>,
}

pub fn carried_over_reply_to_account_id(thread: &ThreadFacts, account_id: i64) -> Option<i64> {
    if thread.account_id == account_id && thread.is_reply {
        thread.in_reply_to_account_id
    } else {
        Some(thread.account_id)
    }
}

pub fn set_conversation(
    account_id: i64,
    in_reply_to_id: Option<i64>,
    reply_column: bool,
    conversation_id: Option<i64>,
    thread: Option<&ThreadFacts>,

    resolved_thread: Option<&ThreadFacts>,
) -> ConversationAssignment {
    let thread = match thread {
        Some(original) if original.reblog_of_id.is_some() => resolved_thread,
        other => other,
    };

    let reply = if reply_column {
        true
    } else {
        !(in_reply_to_id.is_none() && thread.is_none())
    };

    let is_reply = in_reply_to_id.is_some() || reply;

    match (is_reply, thread) {
        (true, Some(thread)) => ConversationAssignment {
            thread_id: Some(thread.id),
            reply,
            in_reply_to_account_id: carried_over_reply_to_account_id(thread, account_id),

            conversation_id: conversation_id.or(thread.conversation_id),
        },
        _ => ConversationAssignment {
            thread_id: thread.map(|thread| thread.id),
            reply,
            in_reply_to_account_id: None,
            conversation_id,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CounterCaches {
    pub account_statuses: bool,
    pub reblog_reblogs: bool,
    pub thread_replies: bool,
}

pub fn counter_caches(status: &Status) -> CounterCaches {
    if status.visibility == Some(Visibility::Direct) {
        return CounterCaches::default();
    }

    CounterCaches {
        account_statuses: true,
        reblog_reblogs: status.is_reblog(),
        thread_replies: status.in_reply_to_id.is_some() && status.is_distributable(),
    }
}

pub fn ordered_media_attachments(attachment_ids: &[i64], ordered_ids: Option<&[i64]>) -> Vec<i64> {
    let mut ordered = match ordered_ids {
        None => {
            let mut sorted = attachment_ids.to_vec();
            sorted.sort_unstable();
            sorted
        }
        Some(order) => order
            .iter()
            .copied()
            .filter(|id| attachment_ids.contains(id))
            .collect(),
    };
    ordered.truncate(MEDIA_ATTACHMENTS_LIMIT);
    ordered
}

pub fn promote_by<T>(items: &mut Vec<T>, matches: impl Fn(&T) -> bool) {
    let Some(mut insert_at) = items.iter().position(|item| !matches(item)) else {
        return;
    };

    let mut index = insert_at + 1;
    while index < items.len() {
        if matches(&items[index]) {
            let item = items.remove(index);
            items.insert(insert_at, item);
            insert_at += 1;
        }
        index += 1;
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewStatus {
    pub account_id: i64,
    pub text: String,
    pub spoiler_text: String,
    pub visibility: i32,
    pub sensitive: bool,
    pub language: Option<String>,
    pub in_reply_to_id: Option<i64>,
    pub reblog_of_id: Option<i64>,
    pub uri: Option<String>,
    pub url: Option<String>,
    pub application_id: Option<i64>,
    pub ordered_media_attachment_ids: Option<Vec<i64>>,
    pub with_quote: bool,
    pub quote_approval_policy: i32,
    pub created_at: Option<chrono::NaiveDateTime>,
    pub override_timestamps: bool,
    pub rate_limit: bool,
}

pub const MODEL_NAME: &str = "status";

fn disallowed_hashtags_entry(
    names: &[String],
) -> crate::app::lib::validation_error_formatter::Entry {
    crate::app::lib::validation_error_formatter::Entry::key(
        MODEL_NAME,
        "text",
        "statuses.disallowed_hashtags",
    )
    .with("tags", names.join(", "))
    .counting(names.len() as i64)
}

pub struct Contents<'a> {
    pub local: bool,
    pub reblog: bool,
    pub with_media: bool,
    pub with_quote: bool,
    pub spoiler_text: &'a str,
    pub text: &'a str,
}

pub async fn validate_contents(pool: &PgPool, contents: &Contents<'_>) -> AppResult<()> {
    let mut errors: Vec<crate::app::lib::validation_error_formatter::Entry> = Vec::new();

    if is_blank(contents.text) && !contents.with_media && !contents.reblog && !contents.with_quote {
        errors.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME, "text", "blank",
        ));
    }

    if contents.local
        && !contents.reblog
        && crate::validators::status_length::is_too_long(contents.spoiler_text, contents.text)
    {
        errors.push(
            crate::app::lib::validation_error_formatter::Entry::key(
                MODEL_NAME,
                "text",
                "statuses.over_character_limit",
            )
            .with(
                "max",
                crate::validators::status_length::MAX_CHARS.to_string(),
            ),
        );
    }

    if let Some(error) = crate::validators::disallowed_hashtags::validate_db(
        pool,
        contents.local,
        contents.reblog,
        contents.text,
    )
    .await?
    {
        errors.push(disallowed_hashtags_entry(&error.names));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

async fn validate(pool: &PgPool, new_status: &NewStatus, local: bool) -> AppResult<()> {
    validate_contents(
        pool,
        &Contents {
            local,
            reblog: new_status.reblog_of_id.is_some(),
            with_media: new_status
                .ordered_media_attachment_ids
                .as_ref()
                .is_some_and(|ids| !ids.is_empty()),
            with_quote: new_status.with_quote,
            spoiler_text: &new_status.spoiler_text,
            text: &new_status.text,
        },
    )
    .await
}

/// `before_validation :prepare_contents, if: :local?`, on every save.
pub fn prepare_contents(text: &mut String, spoiler_text: &mut String) {
    *text = crate::vendor::ruby_string::strip(text).to_owned();
    *spoiler_text = crate::vendor::ruby_string::strip(spoiler_text).to_owned();
}

/// `before_validation :downgrade_quote_policy, if: -> { local? && !distributable? }`, on every
/// save: the quote policy a status is stored with.
pub fn saved_quote_policy(local: bool, visibility: i32, policy: i32) -> i32 {
    if local && !Visibility::from_i32(visibility).is_some_and(Visibility::is_distributable) {
        0
    } else {
        policy
    }
}

pub fn carried_over_reply_to_account_id_from_row(
    thread: &StatusRow,
    account_id: i64,
) -> Option<i64> {
    if thread.account_id == account_id && thread.reply {
        thread.in_reply_to_account_id
    } else {
        Some(thread.account_id)
    }
}

impl StatusRow {
    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        mut new_status: NewStatus,
    ) -> AppResult<Self> {
        let account = crate::models::account::find(pool, new_status.account_id).await?;
        let local = account.is_local();
        if local {
            prepare_contents(&mut new_status.text, &mut new_status.spoiler_text);
        }
        new_status.quote_approval_policy = saved_quote_policy(
            local,
            new_status.visibility,
            new_status.quote_approval_policy,
        );

        if let Some(reblog_of_id) = new_status.reblog_of_id {
            let reblogged = Self::find(pool, reblog_of_id).await?;
            if let Some(inner) = reblogged.reblog_of_id {
                new_status.reblog_of_id = Some(inner);
            }
        }

        validate(pool, &new_status, local).await?;

        let mut thread = match new_status.in_reply_to_id {
            Some(in_reply_to_id) => Some(Self::find(pool, in_reply_to_id).await?),
            None => None,
        };
        if let Some(parent) = &thread {
            if let Some(reblog_of_id) = parent.reblog_of_id {
                let resolved = Self::find(pool, reblog_of_id).await?;
                new_status.in_reply_to_id = Some(resolved.id);
                thread = Some(resolved);
            }
        }

        let reply = new_status.in_reply_to_id.is_some() || thread.is_some();
        let mut in_reply_to_account_id = None;
        let mut conversation_id = None;

        if reply {
            if let Some(parent) = &thread {
                in_reply_to_account_id =
                    carried_over_reply_to_account_id_from_row(parent, new_status.account_id);
                conversation_id = parent.conversation_id;
            }
        }
        let created_conversation = conversation_id.is_none();
        if created_conversation {
            conversation_id = Some(
                crate::models::conversation::Conversation::create(pool, None, None)
                    .await?
                    .id,
            );
        }

        let assigned_id = crate::support::mastodon::snowflake::backdated_id(
            new_status.created_at,
            None,
            new_status.override_timestamps,
            chrono::Utc::now().naive_utc(),
        );
        let insert_source = super::concerns::status::safe_reblog_insert::source_with_id(
            new_status.reblog_of_id,
            assigned_id,
        );
        let id_column = if assigned_id.is_some() { ", id" } else { "" };
        let sql = format!(
            "INSERT INTO statuses (account_id, text, spoiler_text, visibility, sensitive, \
             language, in_reply_to_id, in_reply_to_account_id, reblog_of_id, uri, url, \
             application_id, ordered_media_attachment_ids, quote_approval_policy, \
             conversation_id, reply, local, created_at, updated_at{id_column}) \
             {insert_source} \
             RETURNING {COLUMNS}"
        );

        let row = crate::support::mastodon::snowflake::insert_with_snowflake(assigned_id, |id| {
            let sql = sql.clone();
            let new_status = &new_status;
            async move {
                let query = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(&*sql))
                    .bind(new_status.account_id)
                    .bind(&new_status.text)
                    .bind(&new_status.spoiler_text)
                    .bind(new_status.visibility)
                    .bind(new_status.sensitive)
                    .bind(&new_status.language)
                    .bind(new_status.in_reply_to_id)
                    .bind(in_reply_to_account_id)
                    .bind(new_status.reblog_of_id)
                    .bind(&new_status.uri)
                    .bind(&new_status.url)
                    .bind(new_status.application_id)
                    .bind(&new_status.ordered_media_attachment_ids)
                    .bind(new_status.quote_approval_policy)
                    .bind(conversation_id)
                    .bind(reply)
                    .bind(local)
                    .bind(new_status.created_at);
                match id {
                    Some(id) => query.bind(id).fetch_optional(pool).await,
                    None => query.fetch_optional(pool).await,
                }
            }
        })
        .await?;

        let Some(row) = row else {
            if created_conversation {
                if let Some(conversation_id) = conversation_id {
                    sqlx::query("DELETE FROM conversations WHERE id=$1")
                        .bind(conversation_id)
                        .execute(pool)
                        .await?;
                }
            }
            return Err(
                super::concerns::status::safe_reblog_insert::missing_reblog_error(
                    new_status
                        .reblog_of_id
                        .expect("guarded inserts have a reblog id"),
                ),
            );
        };

        if !reply {
            if let Some(conversation_id) = conversation_id {
                sqlx::query(
                    "UPDATE conversations SET parent_status_id = $2, parent_account_id = $3, \
                     updated_at = (now() AT TIME ZONE 'UTC') \
                     WHERE id = $1 AND parent_status_id IS NULL",
                )
                .bind(conversation_id)
                .bind(row.id)
                .bind(row.account_id)
                .execute(pool)
                .await?;
            }
        }

        row.increment_counter_caches(pool).await?;

        crate::app::lib::rate_limiter::record_rate_limit(
            redis,
            crate::app::lib::rate_limiter::Family::Statuses,
            row.account_id,
            local,
            new_status.rate_limit,
            chrono::Utc::now().timestamp(),
        )
        .await?;

        if local {
            if row.uri.is_none() {
                let hosts = crate::config::Hosts::from_process();
                let routes = crate::config::Routes::from_hosts(&hosts);
                let uris = crate::app::lib::activitypub::tag_manager::Uris::new(routes);
                let target = crate::app::lib::activitypub::tag_manager::Target::Status(
                    crate::app::lib::inline_renderer::status_ref(&row, &account, None),
                );
                let uri = uris.uri_for(&target);
                if let Some(uri) = uri {
                    sqlx::query("UPDATE statuses SET uri = $2 WHERE id = $1")
                        .bind(row.id)
                        .bind(&uri)
                        .execute(pool)
                        .await?;
                }
            }
            if row.is_distributable() {
                crate::app::lib::activity_tracker::increment(redis, "activity:statuses:local")
                    .await?;
            }
        }

        let row = Self::find(pool, row.id).await?;
        super::concerns::status::search_concern::queue_indexes(redis, row.proper_id()).await?;
        Ok(row)
    }

    async fn increment_counter_caches(&self, pool: &PgPool) -> AppResult<()> {
        if Visibility::from_i32(self.visibility) == Some(Visibility::Direct) {
            return Ok(());
        }

        crate::models::account::increment_count(
            pool,
            self.account_id,
            crate::models::account::CounterKey::StatusesCount,
            Some(self.created_at.and_utc()),
        )
        .await?;

        if let Some(reblog_of_id) = self.reblog_of_id {
            let local = Self::find_by_id(pool, reblog_of_id)
                .await?
                .is_some_and(|status| status.uri.is_none());
            crate::models::status_stat::increment_count(
                pool,
                reblog_of_id,
                local,
                Counter::Reblogs,
            )
            .await?;
        }

        if let Some(in_reply_to_id) = self.in_reply_to_id {
            if self.is_distributable() {
                let local = Self::find_by_id(pool, in_reply_to_id)
                    .await?
                    .is_some_and(|status| status.uri.is_none());
                crate::models::status_stat::increment_count(
                    pool,
                    in_reply_to_id,
                    local,
                    Counter::Replies,
                )
                .await?;
            }
        }

        Ok(())
    }
}
pub async fn ancestor_ids(
    pool: &PgPool,
    in_reply_to_id: Option<i64>,
    limit: i64,
) -> AppResult<Vec<i64>> {
    let Some(in_reply_to_id) = in_reply_to_id else {
        return Ok(Vec::new());
    };

    let mut ids: Vec<i64> = sqlx::query_scalar(
        "WITH RECURSIVE search_tree(id, in_reply_to_id, path) AS ( \
             SELECT id, in_reply_to_id, ARRAY[id] FROM statuses WHERE id = $1 \
             UNION ALL \
             SELECT statuses.id, statuses.in_reply_to_id, path || statuses.id \
             FROM search_tree JOIN statuses ON statuses.id = search_tree.in_reply_to_id \
             WHERE NOT statuses.id = ANY(path) \
         ) SELECT id FROM search_tree ORDER BY path LIMIT $2",
    )
    .bind(in_reply_to_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;

    ids.reverse();
    Ok(ids)
}

pub async fn descendant_ids(
    pool: &PgPool,
    id: i64,
    limit: Option<i64>,
    depth: Option<i64>,
) -> AppResult<Vec<i64>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "WITH RECURSIVE search_tree(id, path) AS ( \
             SELECT id, ARRAY[id] FROM statuses WHERE id = $1 \
             UNION ALL \
             SELECT statuses.id, path || statuses.id \
             FROM search_tree JOIN statuses ON statuses.in_reply_to_id = search_tree.id \
             WHERE COALESCE(array_length(path, 1) < $2, TRUE) AND NOT statuses.id = ANY(path) \
         ) SELECT id FROM search_tree ORDER BY path LIMIT $3",
    )
    .bind(id)
    .bind(depth.map(|depth| depth + 1))
    .bind(limit.map(|limit| limit + 1))
    .fetch_all(pool)
    .await?;

    Ok(ids.into_iter().filter(|other| *other != id).collect())
}

pub async fn self_replies(
    pool: &PgPool,
    account_id: i64,
    status_id: i64,
    limit: i64,
) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM statuses \
         WHERE account_id = $1 AND in_reply_to_id = $2 \
           AND deleted_at IS NULL AND visibility IN (0, 1) \
         ORDER BY id ASC LIMIT $3",
    )
    .bind(account_id)
    .bind(status_id)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn conversation_inbox_owners(
    pool: &PgPool,
    status_id: i64,
    account_id: i64,
    visibility: Option<Visibility>,
    account_local: bool,
) -> AppResult<Vec<i64>> {
    if visibility != Some(Visibility::Direct) {
        return Ok(Vec::new());
    }

    let mut owners: Vec<i64> = sqlx::query_scalar(
        "SELECT accounts.id FROM accounts \
         INNER JOIN mentions ON mentions.account_id = accounts.id \
         WHERE mentions.status_id = $1 AND accounts.domain IS NULL \
         ORDER BY accounts.id",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?;

    if account_local {
        owners.push(account_id);
    }
    Ok(owners)
}

pub async fn unlink_from_conversations(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    status_id: i64,
    account_id: i64,
    visibility: Option<Visibility>,
    account_local: bool,
) -> AppResult<()> {
    for owner in
        conversation_inbox_owners(pool, status_id, account_id, visibility, account_local).await?
    {
        crate::models::account_conversation::AccountConversation::remove_status(
            pool, redis, owner, status_id,
        )
        .await?;
    }
    Ok(())
}

pub fn build_snapshot(
    status: &StatusRow,
    snapshot: &crate::models::status_edit::Snapshot<'_>,
) -> crate::models::status_edit::NewStatusEdit {
    let ordered_media_attachment_ids = status.ordered_media_attachment_ids.as_deref();
    let ids = match ordered_media_attachment_ids {
        Some(ids) => ids.to_vec(),
        None => snapshot.all_media_attachment_ids.to_vec(),
    };
    let ordered = ordered_media_attachments(
        snapshot.all_media_attachment_ids,
        ordered_media_attachment_ids,
    );

    crate::models::status_edit::NewStatusEdit {
        status_id: status.id,
        text: status.text.clone(),
        spoiler_text: status.spoiler_text.clone(),
        sensitive: Some(status.sensitive),
        ordered_media_attachment_ids: ids,
        media_descriptions: ordered
            .iter()
            .map(|id| snapshot.descriptions.get(id).cloned().unwrap_or(None))
            .collect(),
        poll_options: snapshot.poll_options.map(<[String]>::to_vec),
        account_id: Some(snapshot.account_id.unwrap_or(status.account_id)),
        created_at: snapshot.at_time.or(status.edited_at),
        quote_id: snapshot.quote_id,
        rate_limit: snapshot.rate_limit,
    }
}

pub async fn status_is_local(pool: &PgPool, status_id: i64) -> AppResult<bool> {
    let row: Option<(Option<bool>, Option<String>)> =
        sqlx::query_as("SELECT local, uri FROM statuses WHERE id = $1")
            .bind(status_id)
            .fetch_optional(pool)
            .await?;
    Ok(match row {
        Some((local, uri)) => local.unwrap_or(false) || uri.is_none(),
        None => true,
    })
}

pub async fn from_text<
    V: crate::app::services::activitypub_process_activity_service::ActorVerifier + Sync,
>(
    verifier: &V,
    context: &mut crate::app::services::activitypub_context::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    text: &str,
) -> AppResult<Vec<i64>> {
    if is_blank(text) {
        return Ok(Vec::new());
    }

    let mut urls: Vec<String> = Vec::new();
    for entity in crate::app::lib::extractor::extract_urls(text) {
        if !urls.contains(&entity.url) {
            urls.push(entity.url);
        }
    }

    let mut found = Vec::new();
    for url in urls {
        let status_id = if context.tag_manager.local_url(&url) {
            crate::app::lib::activitypub_tag_manager::uri_to_status_id(
                context.pool,
                Some(&url),
                context.tag_manager,
            )
            .await?
        } else {
            crate::app::lib::entity_cache::status(verifier, context, storage, &url).await?
        };

        let Some(status_id) = status_id else { continue };
        if distributable_status(context.pool, status_id).await? {
            found.push(status_id);
        }
    }

    Ok(found)
}

async fn distributable_status(pool: &PgPool, status_id: i64) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT visibility IN (0, 1) FROM statuses WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(status_id)
    .fetch_optional(pool)
    .await?
    .unwrap_or(false))
}
