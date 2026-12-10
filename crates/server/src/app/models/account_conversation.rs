use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::{FromRow, PgPool, Postgres, Transaction};

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct AccountConversation {
    pub id: i64,
    pub account_id: i64,
    pub conversation_id: i64,
    pub last_status_id: Option<i64>,
    pub lock_version: i32,
    pub participant_account_ids: Vec<i64>,
    pub status_ids: Vec<i64>,
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
struct StatusConversationFacts {
    id: i64,
    account_id: i64,
    conversation_id: Option<i64>,
}

const COLUMNS: &str = "id, account_id, conversation_id, last_status_id, lock_version, \
                       participant_account_ids, status_ids, unread";

impl AccountConversation {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_conversations WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn participant_accounts(&self, pool: &PgPool) -> AppResult<Vec<i64>> {
        let present: Vec<i64> = sqlx::query_scalar(
            "SELECT accounts.id FROM accounts WHERE accounts.id = ANY($1) ORDER BY accounts.id",
        )
        .bind(&self.participant_account_ids)
        .fetch_all(pool)
        .await?;
        Ok(if present.is_empty() {
            vec![self.account_id]
        } else {
            present
        })
    }

    pub async fn paginate_by_min_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        min_id: Option<i64>,
        max_id: Option<i64>,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_conversations \
             WHERE account_id = $1 \
               AND ($2::bigint IS NULL OR last_status_id > $2) \
               AND ($3::bigint IS NULL OR last_status_id < $3) \
             ORDER BY last_status_id ASC LIMIT $4"
        )))
        .bind(account_id)
        .bind(min_id)
        .bind(max_id)
        .bind(limit)
        .fetch_all(pool)
        .await?)
    }

    pub async fn paginate_by_max_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        max_id: Option<i64>,
        since_id: Option<i64>,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_conversations \
             WHERE account_id = $1 \
               AND ($2::bigint IS NULL OR last_status_id < $2) \
               AND ($3::bigint IS NULL OR last_status_id > $3) \
             ORDER BY last_status_id DESC LIMIT $4"
        )))
        .bind(account_id)
        .bind(max_id)
        .bind(since_id)
        .bind(limit)
        .fetch_all(pool)
        .await?)
    }

    pub async fn to_a_paginated_by_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        max_id: Option<i64>,
        since_id: Option<i64>,
        min_id: Option<i64>,
    ) -> AppResult<Vec<Self>> {
        if min_id.is_some() {
            let mut rows =
                Self::paginate_by_min_id(pool, account_id, limit, min_id, max_id).await?;
            rows.reverse();
            Ok(rows)
        } else {
            Self::paginate_by_max_id(pool, account_id, limit, max_id, since_id).await
        }
    }

    pub async fn add_status(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        recipient_id: i64,
        status_id: i64,
    ) -> AppResult<Self> {
        let mut transaction = pool.begin().await?;
        let (status, participants) =
            status_and_participants(&mut transaction, recipient_id, status_id).await?;
        let conversation_id = status.conversation_id.ok_or_else(|| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    "account_conversation",
                    "conversation",
                    "required",
                ),
            ])
        })?;

        let existing = find_locked(
            &mut transaction,
            recipient_id,
            conversation_id,
            &participants,
        )
        .await?;

        let row = if let Some(mut row) = existing {
            if row.status_ids.contains(&status.id) {
                transaction.commit().await?;
                return Ok(row);
            }

            row.status_ids.push(status.id);
            row.status_ids.sort_unstable();
            row.last_status_id = row.status_ids.last().copied();
            row.unread = status.account_id != recipient_id;
            sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "UPDATE account_conversations SET status_ids=$2, last_status_id=$3, \
                 unread=$4, lock_version=lock_version+1 WHERE id=$1 RETURNING {COLUMNS}"
            )))
            .bind(row.id)
            .bind(&row.status_ids)
            .bind(row.last_status_id)
            .bind(row.unread)
            .fetch_one(&mut *transaction)
            .await?
        } else {
            let inserted = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO account_conversations \
                 (account_id, conversation_id, participant_account_ids, status_ids, \
                  last_status_id, unread) VALUES ($1,$2,$3,$4,$5,$6) \
                 ON CONFLICT (account_id, conversation_id, participant_account_ids) \
                 DO NOTHING RETURNING {COLUMNS}"
            )))
            .bind(recipient_id)
            .bind(conversation_id)
            .bind(&participants)
            .bind(vec![status.id])
            .bind(status.id)
            .bind(status.account_id != recipient_id)
            .fetch_optional(&mut *transaction)
            .await?;

            match inserted {
                Some(row) => row,
                None => {
                    transaction.rollback().await?;
                    return Box::pin(Self::add_status(pool, redis, recipient_id, status_id)).await;
                }
            }
        };

        transaction.commit().await?;
        push_after_commit(redis, &row).await?;
        Ok(row)
    }

    pub async fn remove_status(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        recipient_id: i64,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        let mut transaction = pool.begin().await?;
        let (status, participants) =
            status_and_participants(&mut transaction, recipient_id, status_id).await?;
        let Some(conversation_id) = status.conversation_id else {
            transaction.commit().await?;
            return Ok(None);
        };
        let Some(mut row) = find_locked(
            &mut transaction,
            recipient_id,
            conversation_id,
            &participants,
        )
        .await?
        else {
            transaction.commit().await?;
            return Ok(None);
        };

        row.status_ids.retain(|id| *id != status.id);
        if row.status_ids.is_empty() {
            sqlx::query("DELETE FROM account_conversations WHERE id=$1")
                .bind(row.id)
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
            return Ok(Some(row));
        }

        row.status_ids.sort_unstable();
        row.last_status_id = row.status_ids.last().copied();
        row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE account_conversations SET status_ids=$2, last_status_id=$3, \
             lock_version=lock_version+1 WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(row.id)
        .bind(&row.status_ids)
        .bind(row.last_status_id)
        .fetch_one(&mut *transaction)
        .await?;
        transaction.commit().await?;
        push_after_commit(redis, &row).await?;
        Ok(Some(row))
    }
}

async fn status_and_participants(
    transaction: &mut Transaction<'_, Postgres>,
    recipient_id: i64,
    status_id: i64,
) -> AppResult<(StatusConversationFacts, Vec<i64>)> {
    let status = sqlx::query_as::<_, StatusConversationFacts>(
        "SELECT id, account_id, conversation_id FROM statuses WHERE id=$1",
    )
    .bind(status_id)
    .fetch_one(&mut **transaction)
    .await?;

    let mut participants: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM mentions WHERE status_id=$1 AND silent=FALSE")
            .bind(status_id)
            .fetch_all(&mut **transaction)
            .await?;
    participants.push(status.account_id);
    participants.retain(|id| *id != recipient_id);
    participants.sort_unstable();
    participants.dedup();
    Ok((status, participants))
}

async fn find_locked(
    transaction: &mut Transaction<'_, Postgres>,
    recipient_id: i64,
    conversation_id: i64,
    participants: &[i64],
) -> AppResult<Option<AccountConversation>> {
    Ok(
        sqlx::query_as::<_, AccountConversation>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_conversations \
         WHERE account_id=$1 AND conversation_id=$2 AND participant_account_ids=$3 \
         FOR UPDATE"
        )))
        .bind(recipient_id)
        .bind(conversation_id)
        .bind(participants)
        .fetch_optional(&mut **transaction)
        .await?,
    )
}

async fn push_after_commit(
    redis: &mut ConnectionManager,
    conversation: &AccountConversation,
) -> AppResult<()> {
    let subscribed: bool = redis
        .exists(format!(
            "subscribed:timeline:direct:{}",
            conversation.account_id
        ))
        .await?;
    if subscribed {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::push_conversation(),
            vec![serde_json::Value::from(conversation.id)],
        )
        .await?;
    }
    Ok(())
}
