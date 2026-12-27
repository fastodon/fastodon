use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::{FromRow, PgPool, Postgres, Transaction};

use crate::error::AppResult;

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
        crate::models::application_record::find(pool, "account_conversations", COLUMNS, id).await
    }

    /// `update!(unread:)`: a change bumps `lock_version` and runs `after_commit
    /// :push_to_streaming_api`.
    pub async fn set_unread(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        unread: bool,
    ) -> AppResult<()> {
        let changed: Option<Self> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "UPDATE account_conversations SET unread=$2, lock_version=lock_version+1 \
             WHERE id=$1 AND unread IS DISTINCT FROM $2 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(unread)
        .fetch_optional(pool)
        .await?;
        match changed {
            Some(row) => push_after_commit(redis, &row).await,
            None => Ok(()),
        }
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

    pub async fn to_a_paginated_by_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        cursor: crate::models::concerns::paginable::Cursor,
    ) -> AppResult<Vec<Self>> {
        let page = crate::models::concerns::paginable::to_a_paginated_by_id_on(
            "last_status_id",
            limit,
            cursor,
            2,
        );
        let sql = format!(
            "SELECT {COLUMNS} FROM account_conversations WHERE account_id = $1{}",
            page.sql
        );
        let rows = page
            .fetch_all(
                sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(sql)).bind(account_id),
                pool,
            )
            .await?;
        Ok(rows)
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
            crate::app::lib::validation_error_formatter::error(
                "account_conversation",
                "conversation",
                "required",
            )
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
