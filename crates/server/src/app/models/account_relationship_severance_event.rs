use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};
use crate::models::relationship_severance_event::{EventType, RelationshipSeveranceEvent};
use crate::models::severed_relationship::{Direction, SeveredRelationship};

pub const COLUMNS: &str = "id, account_id, created_at, followers_count, following_count, \
                           relationship_severance_event_id, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountRelationshipSeveranceEvent {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub followers_count: i32,
    pub following_count: i32,
    pub relationship_severance_event_id: i64,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountRelationshipSeveranceEventChanges {
    pub account_id: Option<i64>,
    pub relationship_severance_event_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    AccountMissing,
    EventMissing,
}

pub const MODEL_NAME: &str = "account_relationship_severance_event";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AccountMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "account", "required",
            ),
            Self::EventMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "relationship_severance_event",
                "required",
            ),
        }
    }
}

async fn validate(pool: &PgPool, account_id: i64, event_id: i64) -> AppResult<()> {
    let (account_exists, event_exists): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=$1),\
         EXISTS(SELECT 1 FROM relationship_severance_events WHERE id=$2)",
    )
    .bind(account_id)
    .bind(event_id)
    .fetch_one(pool)
    .await?;
    let mut errors = Vec::new();
    if !account_exists {
        errors.push(ValidationError::AccountMissing.entry());
    }
    if !event_exists {
        errors.push(ValidationError::EventMissing.entry());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

async fn relationship_counts(
    pool: &PgPool,
    account_id: i64,
    event_id: i64,
) -> AppResult<(i32, i32)> {
    let (followers_count, following_count): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*) FILTER (WHERE direction=$3),COUNT(*) FILTER (WHERE direction=$4) \
         FROM severed_relationships WHERE relationship_severance_event_id=$1 \
         AND local_account_id=$2",
    )
    .bind(event_id)
    .bind(account_id)
    .bind(Direction::Passive as i32)
    .bind(Direction::Active as i32)
    .fetch_one(pool)
    .await?;
    Ok((followers_count as i32, following_count as i32))
}

impl AccountRelationshipSeveranceEvent {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_relationship_severance_events WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_relationship_severance_events WHERE account_id=$1"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, account_id: i64, event_id: i64) -> AppResult<Self> {
        validate(pool, account_id, event_id).await?;
        let (followers_count, following_count) =
            relationship_counts(pool, account_id, event_id).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_relationship_severance_events \
             (account_id,followers_count,following_count,relationship_severance_event_id,\
              created_at,updated_at) \
             VALUES ($1,$2,$3,$4,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(followers_count)
        .bind(following_count)
        .bind(event_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn relationship_severance_event(
        &self,
        pool: &PgPool,
    ) -> AppResult<RelationshipSeveranceEvent> {
        RelationshipSeveranceEvent::find(pool, self.relationship_severance_event_id).await
    }

    pub async fn severed_relationships(
        &self,
        pool: &PgPool,
    ) -> AppResult<Vec<SeveredRelationship>> {
        SeveredRelationship::for_event(pool, self.relationship_severance_event_id).await
    }

    pub async fn event_type(&self, pool: &PgPool) -> AppResult<Option<EventType>> {
        Ok(self.relationship_severance_event(pool).await?.event_type())
    }

    pub async fn target_name(&self, pool: &PgPool) -> AppResult<String> {
        Ok(self.relationship_severance_event(pool).await?.target_name)
    }

    pub async fn purged(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(self.relationship_severance_event(pool).await?.purged)
    }

    pub async fn identifier(&self, pool: &PgPool) -> AppResult<String> {
        Ok(format!(
            "{}-{}",
            self.target_name(pool).await?,
            self.created_at.format("%Y-%m-%d")
        ))
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: AccountRelationshipSeveranceEventChanges,
    ) -> AppResult<Self> {
        let account_id = changes.account_id.unwrap_or(self.account_id);
        let event_id = changes
            .relationship_severance_event_id
            .unwrap_or(self.relationship_severance_event_id);
        validate(pool, account_id, event_id).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE account_relationship_severance_events SET account_id=$2,\
             relationship_severance_event_id=$3,updated_at=(now() AT TIME ZONE 'UTC') \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(account_id)
        .bind(event_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM account_relationship_severance_events WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
