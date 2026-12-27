use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KnownType {
    Mention,
    Status,
    Reblog,
    Follow,
    FollowRequest,
    Favourite,
    Poll,
    Update,
    SeveredRelationships,
    ModerationWarning,
    AnnualReport,
    AdminSignUp,
    AdminReport,
    Quote,
    QuotedUpdate,
    AddedToCollection,
    CollectionUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Properties {
    pub filterable: bool,
    pub baseline: bool,
}

impl KnownType {
    pub const ALL: [KnownType; 17] = [
        Self::Mention,
        Self::Status,
        Self::Reblog,
        Self::Follow,
        Self::FollowRequest,
        Self::Favourite,
        Self::Poll,
        Self::Update,
        Self::SeveredRelationships,
        Self::ModerationWarning,
        Self::AnnualReport,
        Self::AdminSignUp,
        Self::AdminReport,
        Self::Quote,
        Self::QuotedUpdate,
        Self::AddedToCollection,
        Self::CollectionUpdate,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mention => "mention",
            Self::Status => "status",
            Self::Reblog => "reblog",
            Self::Follow => "follow",
            Self::FollowRequest => "follow_request",
            Self::Favourite => "favourite",
            Self::Poll => "poll",
            Self::Update => "update",
            Self::SeveredRelationships => "severed_relationships",
            Self::ModerationWarning => "moderation_warning",
            Self::AnnualReport => "annual_report",
            Self::AdminSignUp => "admin.sign_up",
            Self::AdminReport => "admin.report",
            Self::Quote => "quote",
            Self::QuotedUpdate => "quoted_update",
            Self::AddedToCollection => "added_to_collection",
            Self::CollectionUpdate => "collection_update",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.name() == name)
    }

    pub fn properties(self) -> Properties {
        match self {
            Self::Mention => Properties {
                filterable: true,
                baseline: true,
            },
            Self::Status => Properties {
                filterable: false,
                baseline: true,
            },
            Self::Reblog => Properties {
                filterable: true,
                baseline: true,
            },
            Self::Follow => Properties {
                filterable: true,
                baseline: true,
            },
            Self::FollowRequest => Properties {
                filterable: true,
                baseline: true,
            },
            Self::Favourite => Properties {
                filterable: true,
                baseline: true,
            },
            Self::Poll => Properties {
                filterable: false,
                baseline: true,
            },
            Self::Update => Properties {
                filterable: false,
                baseline: true,
            },
            Self::SeveredRelationships => Properties {
                filterable: false,
                baseline: false,
            },
            Self::ModerationWarning => Properties {
                filterable: false,
                baseline: false,
            },
            Self::AnnualReport => Properties {
                filterable: false,
                baseline: true,
            },
            Self::AdminSignUp => Properties {
                filterable: false,
                baseline: false,
            },
            Self::AdminReport => Properties {
                filterable: false,
                baseline: false,
            },
            Self::Quote => Properties {
                filterable: true,
                baseline: true,
            },
            Self::QuotedUpdate => Properties {
                filterable: false,
                baseline: true,
            },
            Self::AddedToCollection => Properties {
                filterable: true,
                baseline: false,
            },
            Self::CollectionUpdate => Properties {
                filterable: false,
                baseline: false,
            },
        }
    }

    pub fn has_target_status_preload(self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::Reblog
                | Self::Mention
                | Self::Quote
                | Self::Favourite
                | Self::Poll
                | Self::Update
                | Self::QuotedUpdate
                | Self::AdminReport
        )
    }
}

pub fn legacy_type_for_activity(activity_type: &str) -> Option<KnownType> {
    match activity_type {
        "Mention" => Some(KnownType::Mention),
        "Status" => Some(KnownType::Reblog),
        "Follow" => Some(KnownType::Follow),
        "FollowRequest" => Some(KnownType::FollowRequest),
        "Favourite" => Some(KnownType::Favourite),
        "Poll" => Some(KnownType::Poll),
        "Quote" => Some(KnownType::Quote),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationType {
    Known(KnownType),
    Other(String),
}

pub const MODEL_NAME: &str = "notification";

impl NotificationType {
    pub fn is_known(&self, known: KnownType) -> bool {
        matches!(self, Self::Known(k) if *k == known)
    }
}

pub fn resolve_type(
    stored_type: Option<&str>,
    activity_type: Option<&str>,
) -> Option<NotificationType> {
    match stored_type {
        Some(stored) => Some(match KnownType::from_name(stored) {
            Some(known) => NotificationType::Known(known),
            None => NotificationType::Other(stored.to_owned()),
        }),
        None => {
            let known = activity_type.and_then(legacy_type_for_activity)?;
            Some(NotificationType::Known(known))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetStatusSource {
    Status,
    StatusReblog,
    FavouriteStatus,
    MentionStatus,
    QuoteStatus,
    PollStatus,
    None,
}

pub fn target_status_source(notification_type: &NotificationType) -> TargetStatusSource {
    let NotificationType::Known(known) = notification_type else {
        return TargetStatusSource::None;
    };

    match known {
        KnownType::Status | KnownType::Update | KnownType::QuotedUpdate => {
            TargetStatusSource::Status
        }
        KnownType::Reblog => TargetStatusSource::StatusReblog,
        KnownType::Favourite => TargetStatusSource::FavouriteStatus,
        KnownType::Mention => TargetStatusSource::MentionStatus,
        KnownType::Quote => TargetStatusSource::QuoteStatus,
        KnownType::Poll => TargetStatusSource::PollStatus,
        _ => TargetStatusSource::None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetCollectionSource {
    CollectionItemCollection,
    Collection,
    None,
}

pub fn target_collection_source(notification_type: &NotificationType) -> TargetCollectionSource {
    match notification_type {
        NotificationType::Known(KnownType::AddedToCollection) => {
            TargetCollectionSource::CollectionItemCollection
        }
        NotificationType::Known(KnownType::CollectionUpdate) => TargetCollectionSource::Collection,
        _ => TargetCollectionSource::None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowsableQuery {
    pub requested_types: Vec<KnownType>,
    pub applies_filtered_false: bool,
    pub applies_from_account: bool,
    pub applies_type_filter: bool,
}

pub fn browsable(
    types: &[&str],
    exclude_types: &[&str],
    from_account_id: Option<i64>,
    include_filtered: bool,
) -> BrowsableQuery {
    let mut requested_types: Vec<KnownType> = if types.is_empty() {
        KnownType::ALL.to_vec()
    } else {
        let mut resolved = Vec::new();
        for candidate in types {
            if let Some(known) = KnownType::from_name(candidate) {
                if !resolved.contains(&known) {
                    resolved.push(known);
                }
            }
        }
        resolved
    };

    let excluded: Vec<KnownType> = exclude_types
        .iter()
        .filter_map(|candidate| KnownType::from_name(candidate))
        .collect();
    requested_types.retain(|known| !excluded.contains(known));

    let from_account_present = from_account_id.is_some();

    BrowsableQuery {
        applies_filtered_false: !(include_filtered || from_account_present),
        applies_from_account: from_account_present,
        applies_type_filter: requested_types.len() != KnownType::ALL.len(),
        requested_types,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FromAccountSource {
    ActivityAccount,
    QuoteQuotedAccount,
    CollectionAccount,
    MentionStatusAccount,
    ActivityId,
    RecipientAccount,
    None,
}

pub fn from_account_source(
    activity_type: &str,
    resolved_type: Option<&NotificationType>,
) -> FromAccountSource {
    match activity_type {
        "Status" => {
            if resolved_type.is_some_and(|t| t.is_known(KnownType::QuotedUpdate)) {
                FromAccountSource::QuoteQuotedAccount
            } else {
                FromAccountSource::ActivityAccount
            }
        }
        "Follow" | "Favourite" | "FollowRequest" | "Poll" | "Report" | "Quote" | "Collection" => {
            FromAccountSource::ActivityAccount
        }
        "CollectionItem" => FromAccountSource::CollectionAccount,
        "Mention" => FromAccountSource::MentionStatusAccount,
        "Account" => FromAccountSource::ActivityId,
        "AccountRelationshipSeveranceEvent" | "AccountWarning" | "GeneratedAnnualReport" => {
            FromAccountSource::RecipientAccount
        }
        _ => FromAccountSource::None,
    }
}

pub async fn resolve_from_account_id(
    pool: &PgPool,
    activity_type: &str,
    activity_id: i64,
    resolved_type: Option<&NotificationType>,
    recipient_id: Option<i64>,
) -> AppResult<Option<i64>> {
    let sql = match from_account_source(activity_type, resolved_type) {
        FromAccountSource::ActivityAccount => {
            let table = activity_table(activity_type);
            return Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT account_id FROM {table} WHERE id=$1"
            )))
            .bind(activity_id)
            .fetch_optional(pool)
            .await?);
        }
        FromAccountSource::QuoteQuotedAccount => {
            "SELECT quoted_account_id FROM quotes WHERE status_id=$1 ORDER BY id ASC LIMIT 1"
        }
        FromAccountSource::CollectionAccount => {
            "SELECT collections.account_id FROM collection_items \
             JOIN collections ON collections.id=collection_items.collection_id \
             WHERE collection_items.id=$1"
        }
        FromAccountSource::MentionStatusAccount => {
            "SELECT statuses.account_id FROM mentions \
             JOIN statuses ON statuses.id=mentions.status_id WHERE mentions.id=$1"
        }
        FromAccountSource::ActivityId => "SELECT id FROM accounts WHERE id=$1",
        FromAccountSource::RecipientAccount => return Ok(recipient_id),
        FromAccountSource::None => return Ok(None),
    };
    Ok(sqlx::query_scalar(sql)
        .bind(activity_id)
        .fetch_optional(pool)
        .await?
        .flatten())
}

fn activity_table(activity_type: &str) -> &'static str {
    match activity_type {
        "Status" => "statuses",
        "Follow" => "follows",
        "Favourite" => "favourites",
        "FollowRequest" => "follow_requests",
        "Poll" => "polls",
        "Report" => "reports",
        "Quote" => "quotes",
        "Collection" => "collections",
        other => unreachable!("{other} is not an account-owned notification activity"),
    }
}

pub async fn resolve_target_status_id(
    pool: &PgPool,
    notification_type: &NotificationType,
    activity_id: i64,
) -> AppResult<Option<i64>> {
    let sql = match target_status_source(notification_type) {
        TargetStatusSource::Status => "SELECT id FROM statuses WHERE id=$1 AND deleted_at IS NULL",
        TargetStatusSource::StatusReblog => {
            "SELECT original.id FROM statuses reblog \
             JOIN statuses original ON original.id=reblog.reblog_of_id \
                                   AND original.deleted_at IS NULL \
             WHERE reblog.id=$1 AND reblog.deleted_at IS NULL"
        }
        TargetStatusSource::FavouriteStatus => {
            "SELECT statuses.id FROM favourites \
             JOIN statuses ON statuses.id=favourites.status_id \
                          AND statuses.deleted_at IS NULL \
             WHERE favourites.id=$1"
        }
        TargetStatusSource::MentionStatus => {
            "SELECT statuses.id FROM mentions \
             JOIN statuses ON statuses.id=mentions.status_id \
                          AND statuses.deleted_at IS NULL \
             WHERE mentions.id=$1"
        }
        TargetStatusSource::QuoteStatus => {
            "SELECT statuses.id FROM quotes \
             JOIN statuses ON statuses.id=quotes.status_id \
                          AND statuses.deleted_at IS NULL \
             WHERE quotes.id=$1"
        }
        TargetStatusSource::PollStatus => {
            "SELECT statuses.id FROM polls \
             JOIN statuses ON statuses.id=polls.status_id \
                          AND statuses.deleted_at IS NULL \
             WHERE polls.id=$1"
        }
        TargetStatusSource::None => return Ok(None),
    };
    Ok(sqlx::query_scalar(sql)
        .bind(activity_id)
        .fetch_optional(pool)
        .await?
        .flatten())
}

pub async fn activity_exists(
    pool: &PgPool,
    activity_type: &str,
    activity_id: i64,
) -> AppResult<bool> {
    let table = match activity_type {
        "Status" => "statuses",
        "Mention" => "mentions",
        "Follow" => "follows",
        "FollowRequest" => "follow_requests",
        "Favourite" => "favourites",
        "Poll" => "polls",
        "Report" => "reports",
        "AccountRelationshipSeveranceEvent" => "account_relationship_severance_events",
        "AccountWarning" => "account_warnings",
        "GeneratedAnnualReport" => "generated_annual_reports",
        "Quote" => "quotes",
        "CollectionItem" => "collection_items",
        "Collection" => "collections",
        "Account" => "accounts",
        _ => return Ok(false),
    };
    Ok(sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM {table} WHERE id=$1)"
    )))
    .bind(activity_id)
    .fetch_one(pool)
    .await?)
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NotificationRow {
    pub id: i64,
    pub account_id: i64,
    pub activity_id: i64,
    pub activity_type: String,
    pub created_at: NaiveDateTime,
    pub filtered: bool,
    pub from_account_id: i64,
    pub group_key: Option<String>,
    #[sqlx(rename = "type")]
    pub notification_type: Option<String>,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone)]
pub struct NewNotification {
    pub account_id: i64,
    pub activity_id: i64,
    pub activity_type: String,
    pub notification_type: String,
    pub filtered: bool,
    pub group_key: Option<String>,
}

/// `by_group_key`, binding the key as `$2` and [`ungrouped_id`] as `$3`: an
/// `ungrouped-<id>` key names that one notification.
pub const BY_GROUP_KEY: &str =
    "(notifications.id = $3 OR ($3 IS NULL AND notifications.group_key = $2))";

pub fn ungrouped_id(group_key: &str) -> Option<i64> {
    group_key.strip_prefix("ungrouped-")?.parse().ok()
}

pub const ROW_COLUMNS: &str = "id, account_id, activity_id, activity_type, created_at, \
    filtered, from_account_id, group_key, type, updated_at";
/// The same columns named by table, for a query that joins `accounts`: both tables have `id`,
/// `created_at` and `updated_at`.
pub const QUALIFIED_ROW_COLUMNS: &str = "notifications.id, notifications.account_id, \
    notifications.activity_id, notifications.activity_type, notifications.created_at, \
    notifications.filtered, notifications.from_account_id, notifications.group_key, \
    notifications.type, notifications.updated_at";
pub const GROUPABLE_NOTIFICATION_TYPES: [&str; 4] =
    ["favourite", "reblog", "follow", "admin.sign_up"];
pub const MAXIMUM_GROUP_SPAN_HOURS: i64 = 12;

impl NotificationRow {
    pub fn resolved_type(&self) -> Option<NotificationType> {
        resolve_type(self.notification_type.as_deref(), Some(&self.activity_type))
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {ROW_COLUMNS} FROM notifications WHERE id = $1"
        )))
        .bind(id)
        .fetch_one(pool)
        .await?)
    }

    /// The notifications of a status's mentions, favourites and poll, which upstream destroys
    /// with them when the status goes.
    pub async fn of_status_dependents(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {ROW_COLUMNS} FROM notifications \
             WHERE (activity_type = 'Mention' \
                    AND activity_id IN (SELECT id FROM mentions WHERE status_id = $1)) \
                OR (activity_type = 'Favourite' \
                    AND activity_id IN (SELECT id FROM favourites WHERE status_id = $1)) \
                OR (activity_type = 'Poll' \
                    AND activity_id IN (SELECT id FROM polls WHERE status_id = $1)) \
             ORDER BY id"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn find_by_activity(
        pool: &PgPool,
        activity_type: &str,
        activity_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {ROW_COLUMNS} FROM notifications \
             WHERE activity_type = $1 AND activity_id = $2 ORDER BY id ASC LIMIT 1"
        )))
        .bind(activity_type)
        .bind(activity_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn activity_exists(&self, pool: &PgPool) -> AppResult<bool> {
        activity_exists(pool, &self.activity_type, self.activity_id).await
    }

    pub async fn without_suspended(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {QUALIFIED_ROW_COLUMNS} FROM notifications \
             JOIN accounts ON accounts.id = notifications.from_account_id \
             WHERE accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn browserable(
        pool: &PgPool,
        types: &[&str],
        exclude_types: &[&str],
        from_account_id: Option<i64>,
        include_filtered: bool,
    ) -> AppResult<Vec<Self>> {
        let decision = browsable(types, exclude_types, from_account_id, include_filtered);
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {ROW_COLUMNS} FROM notifications WHERE TRUE"
        ));
        if decision.applies_filtered_false {
            query.push(" AND filtered = FALSE");
        }
        if decision.applies_from_account {
            query
                .push(" AND from_account_id = ")
                .push_bind(from_account_id.expect("decision guarantees an id"));
        }
        if decision.applies_type_filter {
            let names = decision
                .requested_types
                .iter()
                .map(|kind| kind.name().to_owned())
                .collect::<Vec<_>>();
            query.push(" AND type = ANY(").push_bind(names).push(")");
        }
        Ok(query.build_query_as::<Self>().fetch_all(pool).await?)
    }

    pub async fn browserable_for_account(
        pool: &PgPool,
        account_id: i64,
        browserable: Browserable<'_>,
        from_account_id: Option<i64>,
        limit: i64,
        cursor: crate::models::concerns::paginable::Cursor,
    ) -> AppResult<Vec<Self>> {
        let mut query = Self::browserable_query(
            &format!("SELECT {QUALIFIED_ROW_COLUMNS}"),
            account_id,
            browserable,
            from_account_id,
            limit,
            cursor,
        );
        Ok(cursor.read_back(query.build_query_as::<Self>().fetch_all(pool).await?))
    }

    /// The size of that page, counted in the database (`.count` on the relation).
    pub async fn count_browserable_for_account(
        pool: &PgPool,
        account_id: i64,
        browserable: Browserable<'_>,
        from_account_id: Option<i64>,
        limit: i64,
        cursor: crate::models::concerns::paginable::Cursor,
    ) -> AppResult<i64> {
        let mut query = Self::browserable_query(
            "SELECT COUNT(*) FROM (SELECT notifications.id",
            account_id,
            browserable,
            from_account_id,
            limit,
            cursor,
        );
        query.push(") page");
        Ok(query.build_query_scalar::<i64>().fetch_one(pool).await?)
    }

    fn browserable_query(
        select: &str,
        account_id: i64,
        browserable: Browserable<'_>,
        from_account_id: Option<i64>,
        limit: i64,
        cursor: crate::models::concerns::paginable::Cursor,
    ) -> QueryBuilder<Postgres> {
        let decision = browsable(
            browserable.types,
            browserable.exclude_types,
            from_account_id,
            browserable.include_filtered,
        );
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "{select} FROM notifications \
             JOIN accounts ON accounts.id = notifications.from_account_id \
             WHERE notifications.account_id = "
        ));
        query.push_bind(account_id);
        query.push(" AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL");

        if decision.applies_filtered_false {
            query.push(" AND notifications.filtered = FALSE");
        }
        if decision.applies_from_account {
            query
                .push(" AND notifications.from_account_id = ")
                .push_bind(from_account_id.expect("decision guarantees an id"));
        }
        if decision.applies_type_filter {
            let names = decision
                .requested_types
                .iter()
                .map(|kind| kind.name().to_owned())
                .collect::<Vec<_>>();
            query
                .push(" AND notifications.type = ANY(")
                .push_bind(names)
                .push(")");
        }

        cursor.push_bounds(&mut query, "notifications.id");
        cursor.push_order(&mut query, "notifications.id", limit);
        query
    }

    pub async fn target_status_id(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        let Some(notification_type) = self.resolved_type() else {
            return Ok(None);
        };
        resolve_target_status_id(pool, &notification_type, self.activity_id).await
    }

    pub async fn target_collection_id(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        let Some(notification_type) = self.resolved_type() else {
            return Ok(None);
        };
        match target_collection_source(&notification_type) {
            TargetCollectionSource::Collection => Ok(Some(self.activity_id)),
            TargetCollectionSource::CollectionItemCollection => Ok(sqlx::query_scalar(
                "SELECT collection_id FROM collection_items WHERE id=$1",
            )
            .bind(self.activity_id)
            .fetch_optional(pool)
            .await?),
            TargetCollectionSource::None => Ok(None),
        }
    }

    pub async fn set_group_key(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        let Some(NotificationType::Known(kind)) = self.resolved_type() else {
            return Ok(());
        };
        if self.filtered || !GROUPABLE_NOTIFICATION_TYPES.contains(&kind.name()) {
            return Ok(());
        }
        let prefix = match kind {
            KnownType::Favourite | KnownType::Reblog => {
                let Some(status_id) = self.target_status_id(pool).await? else {
                    return Ok(());
                };
                format!("{}-{status_id}", kind.name())
            }
            KnownType::Follow | KnownType::AdminSignUp => kind.name().to_owned(),
            _ => return Ok(()),
        };
        let activity_table = match self.activity_type.as_str() {
            "Status" => "statuses",
            "Favourite" => "favourites",
            "Follow" => "follows",
            "Account" => "accounts",
            _ => return Ok(()),
        };
        let created_at: NaiveDateTime = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT created_at FROM {activity_table} WHERE id=$1"
        )))
        .bind(self.activity_id)
        .fetch_one(pool)
        .await?;
        let mut hour_bucket = created_at.and_utc().timestamp() / 3600;
        let key = format!("notif-group/{}/{prefix}", self.account_id);
        let previous: Option<i64> = redis.get(&key).await?;
        let previous = previous.unwrap_or(0);
        if hour_bucket < previous + MAXIMUM_GROUP_SPAN_HOURS {
            hour_bucket = previous;
        }
        let _: () = redis
            .set_ex(&key, hour_bucket, (MAXIMUM_GROUP_SPAN_HOURS * 3600) as u64)
            .await?;
        self.group_key = Some(format!("{prefix}-{hour_bucket}"));
        sqlx::query("UPDATE notifications SET group_key=$2,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .bind(&self.group_key)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn paginate_groups_by_max_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        max_id: Option<i64>,
        since_id: Option<i64>,
        grouped_types: Option<&[&str]>,
    ) -> AppResult<Vec<Self>> {
        let page = GroupPage {
            limit,
            ascending: false,
            max_id,
            lower_id: since_id,
        };
        paginate_groups(pool, account_id, page, grouped_types).await
    }

    pub async fn paginate_groups_by_min_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        max_id: Option<i64>,
        min_id: Option<i64>,
        grouped_types: Option<&[&str]>,
    ) -> AppResult<Vec<Self>> {
        let page = GroupPage {
            limit,
            ascending: true,
            max_id,
            lower_id: min_id,
        };
        paginate_groups(pool, account_id, page, grouped_types).await
    }

    pub async fn to_a_grouped_paginated_by_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        max_id: Option<i64>,
        since_id: Option<i64>,
        min_id: Option<i64>,
        grouped_types: Option<&[&str]>,
    ) -> AppResult<Vec<Self>> {
        if min_id.is_some() {
            let mut rows = Self::paginate_groups_by_min_id(
                pool,
                account_id,
                limit,
                max_id,
                min_id,
                grouped_types,
            )
            .await?;
            rows.reverse();
            Ok(rows)
        } else {
            Self::paginate_groups_by_max_id(
                pool,
                account_id,
                limit,
                max_id,
                since_id,
                grouped_types,
            )
            .await
        }
    }

    pub async fn preload_target_status_ids(
        pool: &PgPool,
        notifications: &[Self],
    ) -> AppResult<Vec<i64>> {
        let mut ids = Vec::new();
        for notification in notifications {
            let Some(NotificationType::Known(kind)) = notification.resolved_type() else {
                continue;
            };
            if !kind.has_target_status_preload() {
                continue;
            }
            if let Some(id) = notification.target_status_id(pool).await? {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        Ok(ids)
    }

    pub async fn create(pool: &PgPool, new: NewNotification) -> AppResult<Self> {
        let Some(kind) = KnownType::from_name(&new.notification_type) else {
            return Err(crate::app::lib::validation_error_formatter::error(
                MODEL_NAME,
                "type",
                "inclusion",
            ));
        };
        let from_account_id = derive_from_account_id(
            pool,
            new.account_id,
            new.activity_id,
            &new.activity_type,
            kind,
        )
        .await?
        .ok_or_else(|| {
            crate::app::lib::validation_error_formatter::error(
                MODEL_NAME,
                "from_account",
                "required",
            )
        })?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO notifications \
             (account_id, activity_id, activity_type, filtered, from_account_id, \
              group_key, type, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,now(),now()) RETURNING {ROW_COLUMNS}"
        )))
        .bind(new.account_id)
        .bind(new.activity_id)
        .bind(new.activity_type)
        .bind(new.filtered)
        .bind(from_account_id)
        .bind(new.group_key)
        .bind(new.notification_type)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM notifications WHERE id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM (SELECT 1 FROM notifications \
             WHERE account_id=$1 AND from_account_id=$2 \
               AND type = ANY(ARRAY['mention','quote']) AND filtered=TRUE LIMIT 100) n",
        )
        .bind(self.account_id)
        .bind(self.from_account_id)
        .fetch_one(&mut *transaction)
        .await?;
        if count > 0 {
            sqlx::query(
                "UPDATE notification_requests SET notifications_count=$3, updated_at=now() \
                 WHERE account_id=$1 AND from_account_id=$2",
            )
            .bind(self.account_id)
            .bind(self.from_account_id)
            .bind(count)
            .execute(&mut *transaction)
            .await?;
        } else {
            sqlx::query(
                "DELETE FROM notification_requests WHERE account_id=$1 AND from_account_id=$2",
            )
            .bind(self.account_id)
            .bind(self.from_account_id)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Browserable<'a> {
    pub types: &'a [&'a str],
    pub exclude_types: &'a [&'a str],
    pub include_filtered: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct GroupPage {
    pub limit: i64,
    pub ascending: bool,
    pub max_id: Option<i64>,
    pub lower_id: Option<i64>,
}

async fn paginate_groups(
    pool: &PgPool,
    account_id: i64,
    page: GroupPage,
    grouped_types: Option<&[&str]>,
) -> AppResult<Vec<NotificationRow>> {
    paginate_groups_browserable(
        pool,
        account_id,
        page,
        grouped_types,
        Browserable::default(),
    )
    .await
}

pub async fn paginate_groups_browserable(
    pool: &PgPool,
    account_id: i64,
    page: GroupPage,
    grouped_types: Option<&[&str]>,
    browserable: Browserable<'_>,
) -> AppResult<Vec<NotificationRow>> {
    let select = format!("SELECT {ROW_COLUMNS}");
    let mut query = groups_browserable_query(&select, account_id, page, grouped_types, browserable);
    Ok(query.build_query_as().fetch_all(pool).await?)
}

/// The size of that page, counted in the database (`.count` on the relation).
pub async fn count_groups_browserable(
    pool: &PgPool,
    account_id: i64,
    page: GroupPage,
    grouped_types: Option<&[&str]>,
    browserable: Browserable<'_>,
) -> AppResult<i64> {
    let mut query = groups_browserable_query(
        "SELECT COUNT(*) FROM (SELECT id",
        account_id,
        page,
        grouped_types,
        browserable,
    );
    query.push(") page");
    Ok(query.build_query_scalar().fetch_one(pool).await?)
}

fn groups_browserable_query(
    select: &str,
    account_id: i64,
    page: GroupPage,
    grouped_types: Option<&[&str]>,
    browserable: Browserable<'_>,
) -> QueryBuilder<Postgres> {
    let GroupPage {
        limit,
        ascending,
        max_id,
        lower_id,
    } = page;
    let grouped = grouped_types
        .filter(|types| !types.is_empty())
        .map(|types| {
            let mut values = types
                .iter()
                .filter(|kind| GROUPABLE_NOTIFICATION_TYPES.contains(kind))
                .map(|kind| (*kind).to_owned())
                .collect::<Vec<_>>();
            values.sort();
            values.dedup();
            values
        });
    let mut query = QueryBuilder::<Postgres>::new(format!(
        "{select} FROM (SELECT DISTINCT ON (effective_group) notifications.*, "
    ));
    match grouped.as_ref() {
        Some(types) => {
            query
                .push("COALESCE(CASE WHEN notifications.type=ANY(")
                .push_bind(types)
                .push(
                    ") THEN notifications.group_key END, 'ungrouped-'||notifications.id) \
                       AS effective_group FROM notifications",
                );
        }
        _ => {
            query.push(
                "COALESCE(notifications.group_key,'ungrouped-'||notifications.id) \
                 AS effective_group FROM notifications",
            );
        }
    }
    query
        .push(" JOIN accounts ON accounts.id = notifications.from_account_id")
        .push(" WHERE notifications.account_id=")
        .push_bind(account_id)
        .push(" AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL");

    let decision = browsable(
        browserable.types,
        browserable.exclude_types,
        None,
        browserable.include_filtered,
    );
    if decision.applies_filtered_false {
        query.push(" AND notifications.filtered = FALSE");
    }
    if decision.applies_type_filter {
        let names = decision
            .requested_types
            .iter()
            .map(|kind| kind.name().to_owned())
            .collect::<Vec<_>>();
        query
            .push(" AND notifications.type = ANY(")
            .push_bind(names)
            .push(")");
    }

    if let Some(max_id) = max_id {
        query.push(" AND notifications.id < ").push_bind(max_id);
    }
    if let Some(lower_id) = lower_id {
        query.push(" AND notifications.id > ").push_bind(lower_id);
    }
    let direction = if ascending { "ASC" } else { "DESC" };
    query
        .push(format!(
            " ORDER BY effective_group,notifications.id {direction}) grouped ORDER BY id {direction}"
        ))
        .push(" LIMIT ")
        .push_bind(limit);
    query
}

async fn derive_from_account_id(
    pool: &PgPool,
    recipient_id: i64,
    activity_id: i64,
    activity_type: &str,
    kind: KnownType,
) -> AppResult<Option<i64>> {
    if matches!(
        activity_type,
        "AccountRelationshipSeveranceEvent" | "AccountWarning" | "GeneratedAnnualReport"
    ) {
        return Ok(Some(recipient_id));
    }
    if activity_type == "Account" {
        return Ok(Some(activity_id));
    }
    let sql = match activity_type {
        "Status" if kind == KnownType::QuotedUpdate => {
            "SELECT quoted_account_id FROM quotes WHERE status_id=$1"
        }
        "Status" => "SELECT account_id FROM statuses WHERE id=$1",
        "Follow" => "SELECT account_id FROM follows WHERE id=$1",
        "Favourite" => "SELECT account_id FROM favourites WHERE id=$1",
        "FollowRequest" => "SELECT account_id FROM follow_requests WHERE id=$1",
        "Poll" => "SELECT account_id FROM polls WHERE id=$1",
        "Report" => "SELECT account_id FROM reports WHERE id=$1",
        "Quote" => "SELECT account_id FROM quotes WHERE id=$1",
        "Collection" => "SELECT account_id FROM collections WHERE id=$1",
        "CollectionItem" => {
            "SELECT collections.account_id FROM collection_items \
             JOIN collections ON collections.id=collection_items.collection_id \
             WHERE collection_items.id=$1"
        }
        "Mention" => {
            "SELECT statuses.account_id FROM mentions \
             JOIN statuses ON statuses.id=mentions.status_id WHERE mentions.id=$1"
        }
        _ => return Ok(None),
    };
    Ok(sqlx::query_scalar(sql)
        .bind(activity_id)
        .fetch_optional(pool)
        .await?
        .flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_type_names_round_trip() {
        for known in KnownType::ALL {
            assert_eq!(KnownType::from_name(known.name()), Some(known));
        }
        assert_eq!(KnownType::from_name("bogus"), None);
        assert_eq!(KnownType::from_name("Mention"), None);
    }

    #[test]
    fn resolve_type_prefers_the_stored_column_and_falls_back_to_the_legacy_map() {
        assert_eq!(
            resolve_type(Some("mention"), None),
            Some(NotificationType::Known(KnownType::Mention))
        );
        assert_eq!(
            resolve_type(None, Some("Status")),
            Some(NotificationType::Known(KnownType::Reblog))
        );
        assert_eq!(
            resolve_type(Some("made_up"), None),
            Some(NotificationType::Other("made_up".to_owned()))
        );
        assert_eq!(
            resolve_type(Some(""), Some("Mention")),
            Some(NotificationType::Other(String::new()))
        );
    }

    #[test]
    fn resolve_type_fails_closed_where_ruby_raises() {
        assert_eq!(resolve_type(None, None), None);
        assert_eq!(resolve_type(None, Some("")), None);
        assert_eq!(resolve_type(None, Some("BogusActivity")), None);
    }

    #[test]
    fn target_status_source_covers_every_branch() {
        let cases = [
            (KnownType::Status, TargetStatusSource::Status),
            (KnownType::Update, TargetStatusSource::Status),
            (KnownType::QuotedUpdate, TargetStatusSource::Status),
            (KnownType::Reblog, TargetStatusSource::StatusReblog),
            (KnownType::Favourite, TargetStatusSource::FavouriteStatus),
            (KnownType::Mention, TargetStatusSource::MentionStatus),
            (KnownType::Quote, TargetStatusSource::QuoteStatus),
            (KnownType::Poll, TargetStatusSource::PollStatus),
            (KnownType::Follow, TargetStatusSource::None),
            (KnownType::FollowRequest, TargetStatusSource::None),
            (KnownType::SeveredRelationships, TargetStatusSource::None),
            (KnownType::ModerationWarning, TargetStatusSource::None),
            (KnownType::AnnualReport, TargetStatusSource::None),
            (KnownType::AdminSignUp, TargetStatusSource::None),
            (KnownType::AdminReport, TargetStatusSource::None),
            (KnownType::AddedToCollection, TargetStatusSource::None),
            (KnownType::CollectionUpdate, TargetStatusSource::None),
        ];

        for (known, expected) in cases {
            assert_eq!(
                target_status_source(&NotificationType::Known(known)),
                expected,
                "{known:?}"
            );
        }

        assert_eq!(
            target_status_source(&NotificationType::Other("bogus".to_owned())),
            TargetStatusSource::None
        );
    }

    #[test]
    fn target_collection_source_covers_every_branch() {
        assert_eq!(
            target_collection_source(&NotificationType::Known(KnownType::AddedToCollection)),
            TargetCollectionSource::CollectionItemCollection
        );
        assert_eq!(
            target_collection_source(&NotificationType::Known(KnownType::CollectionUpdate)),
            TargetCollectionSource::Collection
        );
        assert_eq!(
            target_collection_source(&NotificationType::Known(KnownType::Mention)),
            TargetCollectionSource::None
        );
        assert_eq!(
            target_collection_source(&NotificationType::Other("bogus".to_owned())),
            TargetCollectionSource::None
        );
    }

    #[test]
    fn from_account_source_covers_every_branch() {
        let quoted_update = NotificationType::Known(KnownType::QuotedUpdate);
        let reblog = NotificationType::Known(KnownType::Reblog);

        assert_eq!(
            from_account_source("Status", Some(&quoted_update)),
            FromAccountSource::QuoteQuotedAccount
        );
        assert_eq!(
            from_account_source("Status", Some(&reblog)),
            FromAccountSource::ActivityAccount
        );
        assert_eq!(
            from_account_source("Status", None),
            FromAccountSource::ActivityAccount
        );

        for activity_type in [
            "Follow",
            "Favourite",
            "FollowRequest",
            "Poll",
            "Report",
            "Quote",
            "Collection",
        ] {
            assert_eq!(
                from_account_source(activity_type, None),
                FromAccountSource::ActivityAccount,
                "{activity_type}"
            );
        }

        assert_eq!(
            from_account_source("CollectionItem", None),
            FromAccountSource::CollectionAccount
        );
        assert_eq!(
            from_account_source("Mention", None),
            FromAccountSource::MentionStatusAccount
        );
        assert_eq!(
            from_account_source("Account", None),
            FromAccountSource::ActivityId
        );

        for activity_type in [
            "AccountRelationshipSeveranceEvent",
            "AccountWarning",
            "GeneratedAnnualReport",
        ] {
            assert_eq!(
                from_account_source(activity_type, None),
                FromAccountSource::RecipientAccount,
                "{activity_type}"
            );
        }

        assert_eq!(from_account_source("Bogus", None), FromAccountSource::None);
    }

    #[test]
    fn browsable_defaults_to_every_type_and_filters_out_filtered_notifications() {
        let query = browsable(&[], &[], None, false);
        assert_eq!(query.requested_types, KnownType::ALL.to_vec());
        assert!(query.applies_filtered_false);
        assert!(!query.applies_from_account);
        assert!(!query.applies_type_filter);
    }

    #[test]
    fn browsable_from_account_suppresses_the_filtered_condition() {
        let query = browsable(&[], &[], Some(0), false);
        assert!(!query.applies_filtered_false);
        assert!(query.applies_from_account);
        assert!(!query.applies_type_filter);
    }

    #[test]
    fn browsable_deduplicates_and_preserves_the_types_order_not_types_order() {
        let query = browsable(&["reblog", "mention", "reblog"], &[], None, false);
        assert_eq!(
            query.requested_types,
            vec![KnownType::Reblog, KnownType::Mention]
        );
        assert!(query.applies_type_filter);
    }

    #[test]
    fn browsable_drops_unknown_type_names_and_honours_exclusions() {
        let query = browsable(&["mention", "bogus"], &["mention"], None, false);
        assert_eq!(query.requested_types, Vec::new());
        assert!(query.applies_type_filter);
    }
}
