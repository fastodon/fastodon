use chrono::NaiveDateTime;
use sqlx::{PgPool, Postgres, Transaction};

use crate::error::AppResult;

pub const TIMELINES: [&str; 2] = ["home", "notifications"];

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Marker {
    pub id: i64,
    pub user_id: i64,
    pub timeline: String,
    pub last_read_id: i64,
    pub lock_version: i32,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

const COLUMNS: &str = "id, user_id, timeline, last_read_id, lock_version, created_at, updated_at";

#[derive(Debug, Clone, Copy)]
pub enum TimelineAction {
    NoOp,
    Set(i64),
}

pub use crate::models::application_record::StaleObjectError as StaleError;

impl Marker {
    pub async fn for_user_and_timelines(
        pool: &PgPool,
        user_id: i64,
        timelines: &[String],
    ) -> AppResult<Vec<Marker>> {
        if timelines.is_empty() {
            return Ok(Vec::new());
        }

        let rows = sqlx::query_as::<_, Marker>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM markers WHERE user_id = $1 AND timeline = ANY($2)"
        )))
        .bind(user_id)
        .bind(timelines)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    async fn find_or_create<'e, E>(executor: E, user_id: i64, timeline: &str) -> AppResult<Marker>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
    {
        let row = sqlx::query_as::<_, Marker>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO markers (user_id, timeline, last_read_id, lock_version, created_at, updated_at) \
             VALUES ($1, $2, 0, 0, now(), now()) \
             ON CONFLICT (user_id, timeline) DO UPDATE SET timeline = EXCLUDED.timeline \
             RETURNING {COLUMNS}"
        )))
        .bind(user_id)
        .bind(timeline)
        .fetch_one(executor)
        .await?;
        Ok(row)
    }

    async fn set_last_read_id<'e, E>(
        executor: E,
        marker: &Marker,
        new_value: i64,
    ) -> AppResult<Result<Marker, StaleError>>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
    {
        let row = sqlx::query_as::<_, Marker>(sqlx::AssertSqlSafe(format!(
            "UPDATE markers SET last_read_id = $1, lock_version = lock_version + 1, updated_at = now() \
             WHERE id = $2 AND lock_version = $3 \
             RETURNING {COLUMNS}"
        )))
        .bind(new_value)
        .bind(marker.id)
        .bind(marker.lock_version)
        .fetch_optional(executor)
        .await?;

        Ok(row.ok_or(StaleError))
    }

    pub async fn create_or_update(
        pool: &PgPool,
        user_id: i64,
        requested: &[(String, TimelineAction)],
    ) -> AppResult<Result<Vec<(String, Marker)>, StaleError>> {
        let mut tx: Transaction<'_, Postgres> = pool.begin().await?;
        let mut results = Vec::with_capacity(requested.len());

        for (timeline, action) in requested {
            let marker = Self::find_or_create(&mut *tx, user_id, timeline).await?;

            let marker = match *action {
                TimelineAction::Set(new_value) if new_value != marker.last_read_id => {
                    match Self::set_last_read_id(&mut *tx, &marker, new_value).await? {
                        Ok(updated) => updated,
                        Err(StaleError) => {
                            tx.rollback().await?;
                            return Ok(Err(StaleError));
                        }
                    }
                }
                TimelineAction::Set(_) | TimelineAction::NoOp => marker,
            };

            results.push((timeline.clone(), marker));
        }

        tx.commit().await?;
        Ok(Ok(results))
    }
}
