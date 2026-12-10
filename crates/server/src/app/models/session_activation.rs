use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::access_token_extension;
use crate::error::{AppError, AppResult};
use crate::models::concerns::browser_detection::{self, Detection};

pub const DEFAULT_SCOPES: &str = "read write follow";
pub const COLUMNS: &str = "id, access_token_id, created_at, ip::text AS ip, session_id, \
                           updated_at, user_agent, user_id, web_push_subscription_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SessionActivation {
    pub id: i64,
    pub access_token_id: Option<i64>,
    pub created_at: NaiveDateTime,
    pub ip: Option<String>,
    pub session_id: String,
    pub updated_at: NaiveDateTime,
    pub user_agent: String,
    pub user_id: i64,
    pub web_push_subscription_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, sqlx::FromRow)]
struct DependentIds {
    id: i64,
    access_token_id: Option<i64>,
    web_push_subscription_id: Option<i64>,
}

fn dependent_id_sets(rows: &[DependentIds]) -> (Vec<i64>, Vec<i64>, Vec<i64>) {
    let session_ids = rows.iter().map(|row| row.id).collect();
    let mut access_token_ids: Vec<i64> =
        rows.iter().filter_map(|row| row.access_token_id).collect();
    let mut web_push_subscription_ids: Vec<i64> = rows
        .iter()
        .filter_map(|row| row.web_push_subscription_id)
        .collect();
    access_token_ids.sort_unstable();
    access_token_ids.dedup();
    web_push_subscription_ids.sort_unstable();
    web_push_subscription_ids.dedup();
    (session_ids, access_token_ids, web_push_subscription_ids)
}

async fn destroy_rows(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    rows: &[DependentIds],
) -> AppResult<u64> {
    if rows.is_empty() {
        return Ok(0);
    }
    let row_count = rows.len() as u64;
    let (session_ids, access_token_ids, web_push_subscription_ids) = dependent_id_sets(rows);
    let mut transaction = pool.begin().await?;
    if !web_push_subscription_ids.is_empty() {
        sqlx::query("DELETE FROM web_push_subscriptions WHERE id=ANY($1)")
            .bind(&web_push_subscription_ids)
            .execute(&mut *transaction)
            .await?;
    }
    if !access_token_ids.is_empty() {
        sqlx::query("DELETE FROM oauth_access_tokens WHERE id=ANY($1)")
            .bind(&access_token_ids)
            .execute(&mut *transaction)
            .await?;
    }
    sqlx::query("DELETE FROM session_activations WHERE id=ANY($1)")
        .bind(&session_ids)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    crate::app::lib::access_token_extension::publish_kills(redis, &access_token_ids).await?;
    Ok(row_count)
}

impl SessionActivation {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM session_activations WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_session_id(pool: &PgPool, session_id: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM session_activations WHERE session_id=$1"
        )))
        .bind(session_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn touch(
        &mut self,
        pool: &PgPool,
        now: chrono::DateTime<chrono::Utc>,
    ) -> AppResult<()> {
        sqlx::query("UPDATE session_activations SET updated_at=$2 WHERE id=$1")
            .bind(self.id)
            .bind(now.naive_utc())
            .execute(pool)
            .await?;
        self.updated_at = now.naive_utc();
        Ok(())
    }

    pub async fn update_ip(
        &mut self,
        pool: &PgPool,
        now: chrono::DateTime<chrono::Utc>,
        ip: &str,
    ) -> AppResult<()> {
        sqlx::query("UPDATE session_activations SET ip=$2::inet, updated_at=$3 WHERE id=$1")
            .bind(self.id)
            .bind(ip)
            .bind(now.naive_utc())
            .execute(pool)
            .await?;
        self.ip = Some(ip.to_owned());
        self.updated_at = now.naive_utc();
        Ok(())
    }

    pub async fn token(&self, pool: &PgPool) -> AppResult<Option<String>> {
        let Some(access_token_id) = self.access_token_id else {
            return Ok(None);
        };
        Ok(
            sqlx::query_scalar("SELECT token FROM oauth_access_tokens WHERE id=$1")
                .bind(access_token_id)
                .fetch_optional(pool)
                .await?,
        )
    }

    pub fn detection(&self) -> Result<Detection, browser_detection::Error> {
        Detection::new(Some(&self.user_agent))
    }

    pub fn browser(&self) -> Result<&'static str, browser_detection::Error> {
        Ok(self.detection()?.browser())
    }

    pub fn platform(&self) -> Result<&'static str, browser_detection::Error> {
        Ok(self.detection()?.platform())
    }

    pub async fn destroy(
        self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<()> {
        destroy_rows(
            pool,
            redis,
            &[DependentIds {
                id: self.id,
                access_token_id: self.access_token_id,
                web_push_subscription_id: self.web_push_subscription_id,
            }],
        )
        .await?;
        Ok(())
    }
}

pub async fn activate_row(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
    user_agent: Option<&str>,
    ip: Option<&str>,
    max_session_activations: i64,
) -> AppResult<SessionActivation> {
    let mut transaction = pool.begin().await?;
    let application_id: Option<i64> =
        sqlx::query_scalar("SELECT id FROM oauth_applications WHERE superapp=TRUE LIMIT 1")
            .fetch_optional(&mut *transaction)
            .await?;
    let (access_token_id, _) = access_token_extension::create(
        &mut *transaction,
        &access_token_extension::NewAccessToken {
            application_id,
            resource_owner_id: Some(user_id),
            refresh_token: None,
            scopes: DEFAULT_SCOPES,
            expires_in: None,
            created_at: access_token_extension::CreatedAt::UtcNow,
        },
    )
    .await?;
    let session_id = crate::vendor::secure_random::hex(16);
    let activation = sqlx::query_as::<_, SessionActivation>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO session_activations \
         (user_id,access_token_id,session_id,user_agent,ip,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$5::inet,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
         RETURNING {COLUMNS}"
    )))
    .bind(user_id)
    .bind(access_token_id)
    .bind(session_id)
    .bind(browser_detection::normalize_user_agent(user_agent))
    .bind(ip.filter(|value| !is_blank(value)))
    .fetch_one(&mut *transaction)
    .await?;
    let old_rows: Vec<DependentIds> = sqlx::query_as(
        "SELECT id,access_token_id,web_push_subscription_id FROM session_activations \
         WHERE user_id=$1 ORDER BY id DESC OFFSET $2",
    )
    .bind(user_id)
    .bind(max_session_activations)
    .fetch_all(&mut *transaction)
    .await?;
    let (old_session_ids, old_access_token_ids, old_web_push_subscription_ids) =
        dependent_id_sets(&old_rows);
    if !old_web_push_subscription_ids.is_empty() {
        sqlx::query("DELETE FROM web_push_subscriptions WHERE id=ANY($1)")
            .bind(&old_web_push_subscription_ids)
            .execute(&mut *transaction)
            .await?;
    }
    if !old_access_token_ids.is_empty() {
        sqlx::query("DELETE FROM oauth_access_tokens WHERE id=ANY($1)")
            .bind(&old_access_token_ids)
            .execute(&mut *transaction)
            .await?;
    }
    if !old_session_ids.is_empty() {
        sqlx::query("DELETE FROM session_activations WHERE id=ANY($1)")
            .bind(&old_session_ids)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    crate::app::lib::access_token_extension::publish_kills(redis, &old_access_token_ids).await?;
    Ok(activation)
}

pub async fn activate(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
    user_agent: Option<&str>,
    ip: Option<&str>,
    max_session_activations: i64,
) -> AppResult<String> {
    Ok(activate_row(
        pool,
        redis,
        user_id,
        user_agent,
        ip,
        max_session_activations,
    )
    .await?
    .session_id)
}

pub async fn active(pool: &PgPool, session_id: Option<&str>) -> AppResult<bool> {
    let Some(session_id) = session_id else {
        return Ok(false);
    };
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM session_activations WHERE session_id=$1)")
            .bind(session_id)
            .fetch_one(pool)
            .await?,
    )
}

pub async fn deactivate(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    session_id: Option<&str>,
) -> AppResult<()> {
    let Some(session_id) = session_id else {
        return Ok(());
    };
    let rows: Vec<DependentIds> = sqlx::query_as(
        "SELECT id,access_token_id,web_push_subscription_id FROM session_activations \
         WHERE session_id=$1",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?;
    destroy_rows(pool, redis, &rows).await?;
    Ok(())
}

pub async fn exclusive(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
    session_id: &str,
) -> AppResult<()> {
    let rows: Vec<DependentIds> = sqlx::query_as(
        "SELECT id,access_token_id,web_push_subscription_id FROM session_activations \
         WHERE user_id=$1 AND session_id<>$2",
    )
    .bind(user_id)
    .bind(session_id)
    .fetch_all(pool)
    .await?;
    destroy_rows(pool, redis, &rows).await?;
    Ok(())
}

pub async fn destroy_updated_before(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    cutoff: chrono::NaiveDateTime,
    batch_size: i64,
) -> AppResult<u64> {
    let mut destroyed = 0_u64;
    loop {
        let rows: Vec<DependentIds> = sqlx::query_as(
            "SELECT id,access_token_id,web_push_subscription_id FROM session_activations \
             WHERE updated_at < $1 ORDER BY id ASC LIMIT $2",
        )
        .bind(cutoff)
        .bind(batch_size)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            return Ok(destroyed);
        }
        destroyed += destroy_rows(pool, redis, &rows).await?;
    }
}

pub async fn destroy_all(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
) -> AppResult<()> {
    let rows: Vec<DependentIds> = sqlx::query_as(
        "SELECT id,access_token_id,web_push_subscription_id FROM session_activations \
         WHERE user_id=$1",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    destroy_rows(pool, redis, &rows).await?;
    Ok(())
}

pub async fn set_web_push_subscription(
    pool: &PgPool,
    id: i64,
    subscription_id: i64,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE session_activations SET web_push_subscription_id = $2, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(id)
    .bind(subscription_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn clear_web_push_subscription(pool: &PgPool, id: i64) -> AppResult<()> {
    sqlx::query(
        "UPDATE session_activations SET web_push_subscription_id = NULL, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_normalization_detection_and_dependents_match_the_model() {
        assert_eq!(
            DEFAULT_SCOPES.split(' ').collect::<Vec<_>>(),
            ["read", "write", "follow"]
        );
        assert_eq!(browser_detection::normalize_user_agent(None), "");
        let activation = SessionActivation {
            id: 1,
            access_token_id: Some(2),
            created_at: NaiveDateTime::default(),
            ip: Some("127.0.0.1".to_owned()),
            session_id: "session".to_owned(),
            updated_at: NaiveDateTime::default(),
            user_agent: "Mozilla/5.0 (Macintosh) Safari/605.1.15".to_owned(),
            user_id: 3,
            web_push_subscription_id: Some(4),
        };
        assert_eq!(activation.browser().unwrap(), "safari");
        assert_eq!(activation.platform().unwrap(), "mac");
        let rows = [DependentIds {
            id: activation.id,
            access_token_id: activation.access_token_id,
            web_push_subscription_id: activation.web_push_subscription_id,
        }];
        assert_eq!(dependent_id_sets(&rows), (vec![1], vec![2], vec![4]));
    }
}
