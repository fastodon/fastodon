use chrono::NaiveDateTime;
use serde_json::Value;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, year, schema_version, share_key, data, viewed_at, \
                           created_at, updated_at";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct GeneratedAnnualReport {
    pub id: i64,
    pub account_id: i64,
    pub year: i32,
    pub schema_version: i32,
    pub share_key: Option<String>,
    pub data: Value,
    pub viewed_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub fn account_ids(schema_version: i32, account_id: i64, data: &Value) -> Option<Vec<i64>> {
    match schema_version {
        1 => {
            let pluck = |key: &str| -> Vec<i64> {
                data.get(key)
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .map(|row| row.get("account_id").and_then(Value::as_i64).unwrap_or(0))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let mut ids = pluck("most_reblogged_accounts");
            ids.extend(pluck("commonly_interacted_with_accounts"));
            Some(ids)
        }
        2 => Some(vec![account_id]),
        _ => None,
    }
}

pub fn status_ids(data: &Value) -> Vec<Value> {
    data.get("top_statuses")
        .and_then(Value::as_object)
        .map(|map| map.values().cloned().collect())
        .unwrap_or_default()
}

impl GeneratedAnnualReport {
    pub fn is_viewed(&self) -> bool {
        self.viewed_at.is_some()
    }

    pub fn account_ids(&self) -> Option<Vec<i64>> {
        account_ids(self.schema_version, self.account_id, &self.data)
    }

    pub fn status_ids(&self) -> Vec<Value> {
        status_ids(&self.data)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM generated_annual_reports WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_account_and_year(
        pool: &PgPool,
        account_id: i64,
        year: i32,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM generated_annual_reports \
             WHERE account_id = $1 AND year = $2"
        )))
        .bind(account_id)
        .bind(year)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_by_account_year_and_share_key(
        pool: &PgPool,
        account_id: i64,
        year: i32,
        share_key: &str,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM generated_annual_reports \
             WHERE account_id = $1 AND year = $2 AND share_key = $3"
        )))
        .bind(account_id)
        .bind(year)
        .bind(share_key)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn exists(pool: &PgPool, account_id: i64, year: i32) -> AppResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM generated_annual_reports \
             WHERE account_id = $1 AND year = $2)",
        )
        .bind(account_id)
        .bind(year)
        .fetch_one(pool)
        .await?)
    }

    pub async fn pending(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM generated_annual_reports \
             WHERE account_id = $1 AND viewed_at IS NULL ORDER BY id ASC"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        year: i32,
        schema_version: i32,
        data: &Value,
        share_key: &str,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO generated_annual_reports \
             (account_id, year, schema_version, data, share_key, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(year)
        .bind(schema_version)
        .bind(data)
        .bind(share_key)
        .fetch_one(pool)
        .await?)
    }

    pub async fn view(&self, pool: &PgPool) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE generated_annual_reports \
             SET viewed_at = (now() AT TIME ZONE 'UTC'), updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_one_concatenates_two_plucked_lists() {
        let data = json!({
            "most_reblogged_accounts": [{"account_id": 1}, {"account_id": 2}],
            "commonly_interacted_with_accounts": [{"account_id": 3}],
        });
        assert_eq!(account_ids(1, 99, &data), Some(vec![1, 2, 3]));
    }

    #[test]
    fn schema_two_is_just_the_owner_and_anything_else_is_nil() {
        assert_eq!(account_ids(2, 99, &json!({})), Some(vec![99]));
        assert_eq!(account_ids(3, 99, &json!({})), None);
        assert_eq!(account_ids(0, 99, &json!({})), None);
    }

    #[test]
    fn status_ids_are_the_values_of_top_statuses_including_nulls() {
        let data = json!({
            "top_statuses": {
                "by_reblogs": "12",
                "by_favourites": null,
                "by_replies": null,
            }
        });
        let ids = status_ids(&data);
        assert_eq!(ids.len(), 3);
        assert!(ids.contains(&Value::String("12".to_owned())));
        assert_eq!(ids.iter().filter(|value| value.is_null()).count(), 2);
        assert!(status_ids(&json!({})).is_empty());
    }
}
