use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};

pub const COLUMNS: &str = "id, created_at, direction, languages, local_account_id, notify, \
                           relationship_severance_event_id, remote_account_id, show_reblogs, \
                           updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Direction {
    Passive = 0,
    Active = 1,
}

impl Direction {
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Passive),
            1 => Some(Self::Active),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SeveredRelationship {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub direction: i32,
    pub languages: Option<Vec<String>>,
    pub local_account_id: i64,
    pub notify: Option<bool>,
    pub relationship_severance_event_id: i64,
    pub remote_account_id: i64,
    pub show_reblogs: Option<bool>,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSeveredRelationship {
    pub direction: Direction,
    pub languages: Option<Vec<String>>,
    pub local_account_id: i64,
    pub notify: Option<bool>,
    pub relationship_severance_event_id: i64,
    pub remote_account_id: i64,
    pub show_reblogs: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeveredRelationshipChanges {
    pub direction: Option<Direction>,
    pub languages: Option<Option<Vec<String>>>,
    pub local_account_id: Option<i64>,
    pub notify: Option<Option<bool>>,
    pub relationship_severance_event_id: Option<i64>,
    pub remote_account_id: Option<i64>,
    pub show_reblogs: Option<Option<bool>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    EventMissing,
    LocalAccountMissing,
    RemoteAccountMissing,
}

pub const MODEL_NAME: &str = "severed_relationship";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::EventMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "relationship_severance_event",
                "required",
            ),
            Self::LocalAccountMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "local_account",
                "required",
            ),
            Self::RemoteAccountMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "remote_account",
                "required",
            ),
        }
    }
}

pub fn validation_errors(
    event_exists: bool,
    local_account_exists: bool,
    remote_account_exists: bool,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if !event_exists {
        errors.push(ValidationError::EventMissing);
    }
    if !local_account_exists {
        errors.push(ValidationError::LocalAccountMissing);
    }
    if !remote_account_exists {
        errors.push(ValidationError::RemoteAccountMissing);
    }
    errors
}

async fn validate(
    pool: &PgPool,
    event_id: i64,
    local_account_id: i64,
    remote_account_id: i64,
) -> AppResult<()> {
    let (event_exists, local_exists, remote_exists): (bool, bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM relationship_severance_events WHERE id=$1),\
         EXISTS(SELECT 1 FROM accounts WHERE id=$2),\
         EXISTS(SELECT 1 FROM accounts WHERE id=$3)",
    )
    .bind(event_id)
    .bind(local_account_id)
    .bind(remote_account_id)
    .fetch_one(pool)
    .await?;
    let errors = validation_errors(event_exists, local_exists, remote_exists);
    match crate::app::lib::validation_error_formatter::validation_if_any(&errors) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl SeveredRelationship {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM severed_relationships WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_event(pool: &PgPool, event_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM severed_relationships \
             WHERE relationship_severance_event_id=$1"
        )))
        .bind(event_id)
        .fetch_all(pool)
        .await?)
    }

    pub fn direction(&self) -> Option<Direction> {
        Direction::from_i32(self.direction)
    }

    pub fn active(&self) -> bool {
        self.direction == Direction::Active as i32
    }

    pub fn passive(&self) -> bool {
        self.direction == Direction::Passive as i32
    }

    pub fn account_id(&self) -> i64 {
        if self.active() {
            self.local_account_id
        } else {
            self.remote_account_id
        }
    }

    pub fn target_account_id(&self) -> i64 {
        if self.active() {
            self.remote_account_id
        } else {
            self.local_account_id
        }
    }

    pub async fn account(&self, pool: &PgPool) -> AppResult<AccountRow> {
        account::find(pool, self.account_id()).await
    }

    pub async fn target_account(&self, pool: &PgPool) -> AppResult<AccountRow> {
        account::find(pool, self.target_account_id()).await
    }

    pub async fn create(pool: &PgPool, new: NewSeveredRelationship) -> AppResult<Self> {
        validate(
            pool,
            new.relationship_severance_event_id,
            new.local_account_id,
            new.remote_account_id,
        )
        .await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO severed_relationships \
             (direction,languages,local_account_id,notify,relationship_severance_event_id,\
              remote_account_id,show_reblogs,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,(now() AT TIME ZONE 'UTC'),\
                     (now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
        )))
        .bind(new.direction as i32)
        .bind(new.languages)
        .bind(new.local_account_id)
        .bind(new.notify)
        .bind(new.relationship_severance_event_id)
        .bind(new.remote_account_id)
        .bind(new.show_reblogs)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: SeveredRelationshipChanges,
    ) -> AppResult<Self> {
        let direction = changes
            .direction
            .map(|direction| direction as i32)
            .unwrap_or(self.direction);
        let languages = changes.languages.unwrap_or_else(|| self.languages.clone());
        let local_account_id = changes.local_account_id.unwrap_or(self.local_account_id);
        let notify = changes.notify.unwrap_or(self.notify);
        let event_id = changes
            .relationship_severance_event_id
            .unwrap_or(self.relationship_severance_event_id);
        let remote_account_id = changes.remote_account_id.unwrap_or(self.remote_account_id);
        let show_reblogs = changes.show_reblogs.unwrap_or(self.show_reblogs);
        validate(pool, event_id, local_account_id, remote_account_id).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE severed_relationships SET direction=$2,languages=$3,local_account_id=$4,\
             notify=$5,relationship_severance_event_id=$6,remote_account_id=$7,show_reblogs=$8,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(direction)
        .bind(languages)
        .bind(local_account_id)
        .bind(notify)
        .bind(event_id)
        .bind(remote_account_id)
        .bind(show_reblogs)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM severed_relationships WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
