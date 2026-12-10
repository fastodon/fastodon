use std::collections::HashMap;

use sqlx::PgPool;

use crate::error::AppResult;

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
