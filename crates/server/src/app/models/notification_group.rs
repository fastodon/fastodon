use std::collections::HashMap;

use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::notification::{
    NotificationRow, NotificationType, GROUPABLE_NOTIFICATION_TYPES,
};

pub const SAMPLE_ACCOUNTS_SIZE: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationRange {
    pub begin: Option<i64>,
    pub end: Option<i64>,
    pub exclude_end: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginationData {
    pub min_id: Option<i64>,
    pub latest_notification_at: Option<NaiveDateTime>,
}

#[derive(Debug, Clone)]
pub struct NotificationGroup {
    pub group_key: String,
    pub sample_accounts: Vec<AccountRow>,
    pub notifications_count: i64,
    pub notification: NotificationRow,
    pub most_recent_notification_id: Option<i64>,
    pub pagination_data: Option<PaginationData>,
}

#[derive(Debug, Clone)]
struct GroupData {
    most_recent_notification_id: Option<i64>,
    sample_account_ids: Vec<i64>,
    notifications_count: i64,
    pagination_data: Option<PaginationData>,
}

impl NotificationGroup {
    pub async fn from_notifications(
        pool: &PgPool,
        notifications: &[NotificationRow],
        pagination_range: Option<PaginationRange>,
        grouped_types: Option<&[&str]>,
    ) -> AppResult<Vec<Self>> {
        if notifications.is_empty() {
            return Ok(Vec::new());
        }
        let grouped_types = grouped_types
            .filter(|types| !types.is_empty())
            .unwrap_or(&GROUPABLE_NOTIFICATION_TYPES);
        let mut group_keys = Vec::new();
        for notification in notifications {
            if Self::is_grouped(notification, grouped_types) {
                let key = notification
                    .group_key
                    .as_ref()
                    .expect("grouped notification key");
                if !group_keys.contains(key) {
                    group_keys.push(key.clone());
                }
            }
        }
        let account_id = notifications[0].account_id;
        let mut groups_data = HashMap::new();
        for key in group_keys {
            groups_data.insert(
                key.clone(),
                Self::load_group_data(pool, account_id, &key, pagination_range).await?,
            );
        }
        let mut account_ids = Vec::new();
        for data in groups_data.values() {
            for id in &data.sample_account_ids {
                if !account_ids.contains(id) {
                    account_ids.push(*id);
                }
            }
        }
        for notification in notifications {
            if !Self::is_grouped(notification, grouped_types)
                && !account_ids.contains(&notification.from_account_id)
            {
                account_ids.push(notification.from_account_id);
            }
        }
        let accounts = if account_ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM accounts WHERE id=ANY($1)",
                crate::models::account::COLUMNS
            )))
            .bind(&account_ids)
            .fetch_all(pool)
            .await?
        };
        let accounts_map: HashMap<i64, AccountRow> = accounts
            .into_iter()
            .map(|account| (account.id, account))
            .collect();
        let mut groups = Vec::with_capacity(notifications.len());
        for notification in notifications {
            if Self::is_grouped(notification, grouped_types) {
                let key = notification
                    .group_key
                    .clone()
                    .expect("grouped notification key");
                let data = groups_data.get(&key).ok_or_else(|| {
                    AppError::Internal(format!("missing notification group data for {key}"))
                })?;
                let sample_accounts = data
                    .sample_account_ids
                    .iter()
                    .filter_map(|id| accounts_map.get(id).cloned())
                    .collect();
                groups.push(Self {
                    group_key: key,
                    sample_accounts,
                    notifications_count: data.notifications_count,
                    notification: notification.clone(),
                    most_recent_notification_id: data.most_recent_notification_id,
                    pagination_data: data.pagination_data.clone(),
                });
            } else {
                let sample_account = accounts_map
                    .get(&notification.from_account_id)
                    .cloned()
                    .ok_or(AppError::NotFound)?;
                groups.push(Self {
                    group_key: format!("ungrouped-{}", notification.id),
                    sample_accounts: vec![sample_account],
                    notifications_count: 1,
                    notification: notification.clone(),
                    most_recent_notification_id: Some(notification.id),
                    pagination_data: pagination_range.map(|_| PaginationData {
                        min_id: Some(notification.id),
                        latest_notification_at: Some(notification.created_at),
                    }),
                });
            }
        }
        Ok(groups)
    }

    fn is_grouped(notification: &NotificationRow, grouped_types: &[&str]) -> bool {
        notification.group_key.is_some()
            && notification
                .resolved_type()
                .as_ref()
                .is_some_and(|kind| grouped_types.contains(&Self::type_name(kind)))
    }

    fn type_name(kind: &NotificationType) -> &str {
        match kind {
            NotificationType::Known(kind) => kind.name(),
            NotificationType::Other(kind) => kind,
        }
    }

    async fn load_group_data(
        pool: &PgPool,
        account_id: i64,
        group_key: &str,
        pagination_range: Option<PaginationRange>,
    ) -> AppResult<GroupData> {
        let upper = pagination_range.and_then(|range| range.end);
        let exclude_end = pagination_range.is_some_and(|range| range.exclude_end);
        let rows: Vec<(i64, i64, NaiveDateTime)> = sqlx::query_as(
            "SELECT id,from_account_id,created_at FROM notifications WHERE account_id=$1 AND group_key=$2 AND ($3::bigint IS NULL OR ($4 AND id<$3) OR (NOT $4 AND id<=$3)) ORDER BY id DESC",
        )
        .bind(account_id)
        .bind(group_key)
        .bind(upper)
        .bind(exclude_end)
        .fetch_all(pool)
        .await?;
        let pagination_data = match pagination_range {
            None => None,
            Some(range) => {
                let min_id: Option<i64> = sqlx::query_scalar(
                    "SELECT id FROM notifications WHERE account_id=$1 AND group_key=$2 AND id>=COALESCE($3,0) ORDER BY id ASC LIMIT 1",
                )
                .bind(account_id)
                .bind(group_key)
                .bind(range.begin)
                .fetch_optional(pool)
                .await?;
                Some(PaginationData {
                    min_id,
                    latest_notification_at: rows.first().map(|row| row.2),
                })
            }
        };
        Ok(GroupData {
            most_recent_notification_id: rows.first().map(|row| row.0),
            sample_account_ids: rows
                .iter()
                .take(SAMPLE_ACCOUNTS_SIZE as usize)
                .map(|row| row.1)
                .collect(),
            notifications_count: rows.len() as i64,
            pagination_data,
        })
    }

    pub fn notification_type(&self) -> Option<NotificationType> {
        self.notification.resolved_type()
    }

    pub async fn target_status_id(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        self.notification.target_status_id(pool).await
    }

    pub async fn target_collection_id(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        self.notification.target_collection_id(pool).await
    }

    pub async fn presenter_group(
        &self,
        pool: &PgPool,
    ) -> AppResult<crate::app::presenters::grouped_notifications_presenter::Group> {
        Ok(
            crate::app::presenters::grouped_notifications_presenter::Group {
                target_status: self.target_status_id(pool).await?,
                sample_accounts: self
                    .sample_accounts
                    .iter()
                    .map(|account| account.id)
                    .collect(),
            },
        )
    }
}
