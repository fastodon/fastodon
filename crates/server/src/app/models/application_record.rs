use std::collections::HashMap;

use sqlx::PgPool;

use crate::error::AppResult;

/// `ActiveRecord::StaleObjectError`: the row's `lock_version` moved on since it was read.
#[derive(Debug)]
pub struct StaleObjectError;

/// Unrescued, as in `UpdateStatusService`, it is a 500.
impl From<StaleObjectError> for crate::error::AppError {
    fn from(_: StaleObjectError) -> Self {
        Self::Internal("ActiveRecord::StaleObjectError".to_owned())
    }
}

pub fn sanitize_sql_like(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

/// `Model.find(id)`: the row of `table` with `id`, or `NotFound`.
pub async fn find<T>(pool: &PgPool, table: &str, columns: &str, id: i64) -> AppResult<T>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
{
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {columns} FROM {table} WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or(crate::error::AppError::NotFound)
}

/// `Model.find_by(id:)`: the row of `table` with `id`, if there is one.
pub async fn find_by_id<T>(
    pool: &PgPool,
    table: &str,
    columns: &str,
    id: i64,
) -> AppResult<Option<T>>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
{
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {columns} FROM {table} WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn find_in_order<T>(
    pool: &PgPool,
    table: &str,
    columns: &str,
    ids: &[i64],
    id: impl Fn(&T) -> i64,
) -> AppResult<Vec<Option<T>>>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin + Clone,
{
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<T> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {columns} FROM {table} WHERE id = ANY($1)"
    )))
    .bind(ids)
    .fetch_all(pool)
    .await?;
    let mut by_id: HashMap<i64, T> = rows.into_iter().map(|row| (id(&row), row)).collect();
    let last: HashMap<i64, usize> = ids
        .iter()
        .enumerate()
        .map(|(index, id)| (*id, index))
        .collect();
    Ok(ids
        .iter()
        .enumerate()
        .map(|(index, id)| {
            if last[id] == index {
                by_id.remove(id)
            } else {
                by_id.get(id).cloned()
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_like_pattern_escapes_the_wildcards() {
        assert_eq!(
            sanitize_sql_like("https://a_b.example"),
            "https://a\\_b.example"
        );
        assert_eq!(sanitize_sql_like("100%"), "100\\%");
        assert_eq!(sanitize_sql_like("a\\b"), "a\\\\b");
    }
}
