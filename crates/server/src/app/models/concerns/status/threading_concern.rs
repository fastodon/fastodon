use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::StatusRow;

pub fn ancestors_cache_key(status_id: i64) -> String {
    format!("ancestors:{status_id}")
}

pub async fn ancestor_statuses(
    pool: &PgPool,
    in_reply_to_id: i64,
    limit: i64,
) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "WITH RECURSIVE search_tree(id, in_reply_to_id, path) \
         AS ( \
           SELECT id, in_reply_to_id, ARRAY[id] \
           FROM statuses \
           WHERE id = $1 \
           UNION ALL \
           SELECT statuses.id, statuses.in_reply_to_id, path || statuses.id \
           FROM search_tree \
           JOIN statuses ON statuses.id = search_tree.in_reply_to_id \
           WHERE NOT statuses.id = ANY(path) \
         ) \
         SELECT id \
         FROM search_tree \
         ORDER BY path \
         LIMIT $2",
    )
    .bind(in_reply_to_id)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn ancestor_ids(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status_id: i64,
    in_reply_to_id: i64,
    limit: i64,
) -> AppResult<Vec<i64>> {
    let key = ancestors_cache_key(status_id);
    let cached = crate::config::cache::read(redis, &key).await?;

    let usable = cached.as_ref().and_then(|value| {
        let cached_limit = value.get("limit")?.as_i64()?;
        if cached_limit < limit {
            return None;
        }
        let ids = value.get("ids")?.as_array()?;
        Some(ids.iter().filter_map(Value::as_i64).collect::<Vec<i64>>())
    });

    if let Some(ids) = usable {
        let start = ids.len().saturating_sub(limit.max(0) as usize);
        return Ok(ids[start..].to_vec());
    }

    let mut ids = ancestor_statuses(pool, in_reply_to_id, limit).await?;
    ids.reverse();
    crate::config::cache::write(redis, &key, &json!({ "limit": limit, "ids": ids })).await?;
    Ok(ids)
}

pub async fn descendant_ids(
    pool: &PgPool,
    status_id: i64,
    limit: i64,
    depth: Option<i64>,
) -> AppResult<Vec<i64>> {
    let depth = depth.map(|depth| depth + 1);
    let limit = limit + 1;

    let ids = sqlx::query_scalar::<_, i64>(
        "WITH RECURSIVE search_tree(id, path) AS ( \
           SELECT id, ARRAY[id] \
           FROM statuses \
           WHERE id = $1 \
         UNION ALL \
           SELECT statuses.id, path || statuses.id \
           FROM search_tree \
           JOIN statuses ON statuses.in_reply_to_id = search_tree.id \
           WHERE COALESCE(array_length(path, 1) < $3, TRUE) AND NOT statuses.id = ANY(path) \
         ) \
         SELECT id \
         FROM search_tree \
         ORDER BY path \
         LIMIT $2",
    )
    .bind(status_id)
    .bind(limit)
    .bind(depth)
    .fetch_all(pool)
    .await?;

    Ok(ids.into_iter().filter(|id| *id != status_id).collect())
}

pub async fn permitted_statuses_from_ids(
    pool: &PgPool,
    ids: &[i64],
    viewer_account_id: Option<i64>,
) -> AppResult<Vec<StatusRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let rows = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM statuses WHERE deleted_at IS NULL AND id = ANY($1) ORDER BY id DESC",
        crate::models::status::COLUMNS
    )))
    .bind(ids)
    .fetch_all(pool)
    .await?;

    let mut kept = Vec::with_capacity(rows.len());
    for row in rows {
        let facts = crate::policies::status_policy::LoadedStatusFilterFacts::load(
            pool,
            row.id,
            viewer_account_id,
        )
        .await?;
        if !facts.filtered() {
            kept.push(row);
        }
    }

    kept.sort_by_key(|row| {
        ids.iter()
            .position(|id| *id == row.id)
            .unwrap_or(usize::MAX)
    });
    Ok(kept)
}

pub fn promote_by<T>(items: &mut Vec<T>, promoted: impl Fn(&T) -> bool) {
    let Some(mut insert_at) = items.iter().position(|item| !promoted(item)) else {
        return;
    };

    let mut index = insert_at + 1;
    while index < items.len() {
        if promoted(&items[index]) {
            let item = items.remove(index);
            items.insert(insert_at, item);
            insert_at += 1;
        }
        index += 1;
    }
}

pub fn promote_self_replies(statuses: &mut Vec<StatusRow>) {
    promote_by(statuses, |status| {
        status.in_reply_to_account_id == Some(status.account_id)
    });
}

pub async fn ancestors(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    limit: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Vec<StatusRow>> {
    let Some(in_reply_to_id) = status.in_reply_to_id else {
        return Ok(Vec::new());
    };
    let ids = ancestor_ids(pool, redis, status.id, in_reply_to_id, limit).await?;
    permitted_statuses_from_ids(pool, &ids, viewer_account_id).await
}

pub async fn descendants(
    pool: &PgPool,
    status: &StatusRow,
    limit: i64,
    viewer_account_id: Option<i64>,
    depth: Option<i64>,
) -> AppResult<Vec<StatusRow>> {
    let ids = descendant_ids(pool, status.id, limit, depth).await?;
    let mut statuses = permitted_statuses_from_ids(pool, &ids, viewer_account_id).await?;
    promote_self_replies(&mut statuses);
    Ok(statuses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn promote(items: &[(i64, bool)]) -> Vec<i64> {
        let mut items = items.to_vec();
        promote_by(&mut items, |(_, is_self)| *is_self);
        items.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn self_replies_move_ahead_of_the_first_other_reply() {
        assert_eq!(
            promote(&[(1, true), (2, false), (3, true), (4, false), (5, true)]),
            [1, 3, 5, 2, 4]
        );
    }

    #[test]
    fn a_uniform_list_is_left_alone_either_way() {
        assert_eq!(promote(&[(1, true), (2, true)]), [1, 2]);
        assert_eq!(promote(&[(1, false), (2, false)]), [1, 2]);
    }

    #[test]
    fn the_leading_run_keeps_its_order() {
        assert_eq!(promote(&[(1, false), (2, true), (3, true)]), [2, 3, 1]);
    }
}
