use sqlx::{PgPool, Postgres, Transaction};

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, follow_id, follow_request_id, list_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ListAccount {
    pub id: i64,
    pub account_id: i64,
    pub follow_id: Option<i64>,
    pub follow_request_id: Option<i64>,
    pub list_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    AccountTaken,
    MustBeFollowing,
    FollowInvalid,
    FollowRequestInvalid,
}

impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::AccountTaken => "Account is already on the list",
            Self::MustBeFollowing => "Account must be a followed account",
            Self::FollowInvalid => "Follow is invalid",
            Self::FollowRequestInvalid => "Follow request is invalid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Relationship {
    pub follow_id: Option<i64>,
    pub follow_request_id: Option<i64>,
    pub follow_target_account_id: Option<i64>,
    pub follow_request_target_account_id: Option<i64>,
}

pub fn validate(
    account_id: i64,
    list_owner_account_id: i64,
    account_taken: bool,
    relationship: &Relationship,
) -> Vec<Error> {
    let mut errors = Vec::new();
    if account_taken {
        errors.push(Error::AccountTaken);
    }
    if list_owner_account_id == account_id {
        return errors;
    }
    if relationship.follow_id.is_none() && relationship.follow_request_id.is_none() {
        errors.push(Error::MustBeFollowing);
    }
    if relationship.follow_id.is_some() && relationship.follow_target_account_id != Some(account_id)
    {
        errors.push(Error::FollowInvalid);
    }
    if relationship.follow_request_id.is_some()
        && relationship.follow_request_target_account_id != Some(account_id)
    {
        errors.push(Error::FollowRequestInvalid);
    }
    errors
}

impl ListAccount {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM list_accounts WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn active(pool: &PgPool, list_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM list_accounts \
             WHERE list_id = $1 AND follow_id IS NOT NULL ORDER BY id"
        )))
        .bind(list_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, list_id: i64, account_id: i64) -> AppResult<Self> {
        let mut transaction = pool.begin().await?;
        let row = Self::create_in(&mut transaction, list_id, account_id).await?;
        transaction.commit().await?;
        Ok(row)
    }

    pub async fn create_in(
        transaction: &mut Transaction<'_, Postgres>,
        list_id: i64,
        account_id: i64,
    ) -> AppResult<Self> {
        let list_owner_account_id: i64 =
            sqlx::query_scalar("SELECT account_id FROM lists WHERE id = $1")
                .bind(list_id)
                .fetch_optional(&mut **transaction)
                .await?
                .ok_or(AppError::NotFound)?;

        let relationship = if list_owner_account_id == account_id {
            Relationship::default()
        } else {
            resolve_relationship_in(transaction, list_owner_account_id, account_id).await?
        };

        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM list_accounts WHERE list_id = $1 AND account_id = $2)",
        )
        .bind(list_id)
        .bind(account_id)
        .fetch_one(&mut **transaction)
        .await?;

        if let Some(error) =
            validate(account_id, list_owner_account_id, taken, &relationship).first()
        {
            return Err(AppError::Validation(error.message().to_owned()));
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO list_accounts (list_id, account_id, follow_id, follow_request_id) \
             VALUES ($1,$2,$3,$4) RETURNING {COLUMNS}"
        )))
        .bind(list_id)
        .bind(account_id)
        .bind(relationship.follow_id)
        .bind(relationship.follow_request_id)
        .fetch_one(&mut **transaction)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM list_accounts WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

async fn resolve_relationship_in(
    transaction: &mut Transaction<'_, Postgres>,
    list_owner_account_id: i64,
    account_id: i64,
) -> AppResult<Relationship> {
    let follow: Option<(i64, i64)> = sqlx::query_as(
        "SELECT id, target_account_id FROM follows \
         WHERE account_id = $1 AND target_account_id = $2",
    )
    .bind(list_owner_account_id)
    .bind(account_id)
    .fetch_optional(&mut **transaction)
    .await?;
    if let Some((follow_id, target)) = follow {
        return Ok(Relationship {
            follow_id: Some(follow_id),
            follow_target_account_id: Some(target),
            ..Relationship::default()
        });
    }
    let request: Option<(i64, i64)> = sqlx::query_as(
        "SELECT id, target_account_id FROM follow_requests \
         WHERE account_id = $1 AND target_account_id = $2",
    )
    .bind(list_owner_account_id)
    .bind(account_id)
    .fetch_optional(&mut **transaction)
    .await?;
    Ok(match request {
        Some((request_id, target)) => Relationship {
            follow_request_id: Some(request_id),
            follow_request_target_account_id: Some(target),
            ..Relationship::default()
        },
        None => Relationship::default(),
    })
}
