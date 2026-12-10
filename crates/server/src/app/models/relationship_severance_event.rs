use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::account::{AccountRow, COLUMNS as ACCOUNT_COLUMNS};
use crate::models::follow::Follow;
use crate::models::severed_relationship::{Direction, SeveredRelationship};

pub const COLUMNS: &str = "id, created_at, purged, target_name, type AS kind, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum EventType {
    DomainBlock = 0,
    UserDomainBlock = 1,
    AccountSuspension = 2,
}

impl EventType {
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::DomainBlock),
            1 => Some(Self::UserDomainBlock),
            2 => Some(Self::AccountSuspension),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::DomainBlock => "domain_block",
            Self::UserDomainBlock => "user_domain_block",
            Self::AccountSuspension => "account_suspension",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RelationshipSeveranceEvent {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub purged: bool,
    pub target_name: String,
    pub kind: i32,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelationshipSeveranceEventChanges {
    pub kind: Option<EventType>,
    pub purged: Option<bool>,
    pub target_name: Option<String>,
}

impl RelationshipSeveranceEvent {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM relationship_severance_events WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(pool: &PgPool, kind: EventType, target_name: &str) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO relationship_severance_events \
             (type,target_name,purged,created_at,updated_at) \
             VALUES ($1,$2,FALSE,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(kind as i32)
        .bind(target_name)
        .fetch_one(pool)
        .await?)
    }

    pub async fn severed_relationships(
        &self,
        pool: &PgPool,
    ) -> AppResult<Vec<SeveredRelationship>> {
        SeveredRelationship::for_event(pool, self.id).await
    }

    pub async fn affected_local_accounts(&self, pool: &PgPool) -> AppResult<Vec<AccountRow>> {
        Ok(sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id IN \
             (SELECT local_account_id FROM severed_relationships \
              WHERE relationship_severance_event_id=$1)"
        )))
        .bind(self.id)
        .fetch_all(pool)
        .await?)
    }

    pub fn event_type(&self) -> Option<EventType> {
        EventType::from_i32(self.kind)
    }

    pub fn purged(&self) -> bool {
        self.purged
    }

    pub async fn import_from_active_follows(
        &self,
        pool: &PgPool,
        follows: &[Follow],
    ) -> AppResult<u64> {
        self.import_from_follows(pool, follows, true).await
    }

    pub async fn import_from_passive_follows(
        &self,
        pool: &PgPool,
        follows: &[Follow],
    ) -> AppResult<u64> {
        self.import_from_follows(pool, follows, false).await
    }

    async fn import_from_follows(
        &self,
        pool: &PgPool,
        follows: &[Follow],
        active: bool,
    ) -> AppResult<u64> {
        if follows.is_empty() {
            return Ok(0);
        }
        let timestamp: NaiveDateTime = sqlx::query_scalar("SELECT now() AT TIME ZONE 'UTC'")
            .fetch_one(pool)
            .await?;
        let mut transaction = pool.begin().await?;
        let mut inserted = 0;
        for follow in follows {
            let (local_account_id, remote_account_id, direction) = if active {
                (
                    follow.account_id,
                    follow.target_account_id,
                    Direction::Active,
                )
            } else {
                (
                    follow.target_account_id,
                    follow.account_id,
                    Direction::Passive,
                )
            };
            inserted += sqlx::query(
                "INSERT INTO severed_relationships \
                 (direction,languages,local_account_id,notify,relationship_severance_event_id,\
                  remote_account_id,show_reblogs,created_at,updated_at) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$8) ON CONFLICT DO NOTHING",
            )
            .bind(direction as i32)
            .bind(&follow.languages)
            .bind(local_account_id)
            .bind(follow.notify)
            .bind(self.id)
            .bind(remote_account_id)
            .bind(follow.show_reblogs)
            .bind(timestamp)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        }
        transaction.commit().await?;
        Ok(inserted)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: RelationshipSeveranceEventChanges,
    ) -> AppResult<Self> {
        let kind = changes.kind.map(|kind| kind as i32).unwrap_or(self.kind);
        let purged = changes.purged.unwrap_or(self.purged);
        let target_name = changes
            .target_name
            .unwrap_or_else(|| self.target_name.clone());
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE relationship_severance_events SET type=$2,purged=$3,target_name=$4,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(kind)
        .bind(purged)
        .bind(target_name)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM severed_relationships WHERE relationship_severance_event_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM relationship_severance_events WHERE id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }
}
