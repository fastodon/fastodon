#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    pub max_id: Option<i64>,
    pub since_id: Option<i64>,
    pub min_id: Option<i64>,
}

impl Cursor {
    pub fn new(max_id: Option<i64>, since_id: Option<i64>, min_id: Option<i64>) -> Self {
        Self {
            max_id,
            since_id,
            min_id,
        }
    }

    pub fn is_min_id_paged(&self) -> bool {
        self.min_id.is_some()
    }

    /// `to_a_paginated_by_id`'s id bounds and order: a min_id page reads oldest first.
    fn bounds(&self) -> ([(&'static str, Option<i64>); 2], &'static str) {
        if self.is_min_id_paged() {
            ([(">", self.min_id), ("<", self.max_id)], "ASC")
        } else {
            ([("<", self.max_id), (">", self.since_id)], "DESC")
        }
    }

    /// The bounds on a `QueryBuilder`; `push_order` adds the order and limit after any GROUP BY.
    pub fn push_bounds(&self, query: &mut sqlx::QueryBuilder<sqlx::Postgres>, column: &str) {
        for (operator, value) in self.bounds().0 {
            if let Some(value) = value {
                query
                    .push(format!(" AND {column} {operator} "))
                    .push_bind(value);
            }
        }
    }

    pub fn push_order(
        &self,
        query: &mut sqlx::QueryBuilder<sqlx::Postgres>,
        column: &str,
        limit: i64,
    ) {
        query
            .push(format!(" ORDER BY {column} {} LIMIT ", self.bounds().1))
            .push_bind(limit);
    }

    /// Reads a min_id page back newest first, as `to_a_paginated_by_id` does.
    pub fn read_back<T>(&self, mut rows: Vec<T>) -> Vec<T> {
        if self.is_min_id_paged() {
            rows.reverse();
        }
        rows
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub sql: String,
    pub binds: Vec<i64>,
    pub reverse_after_fetch: bool,
}

impl Page {
    /// Binds the page after `query`'s own placeholders, fetches, and reads a min_id page back
    /// newest first.
    pub async fn fetch_all<'q, O>(
        &self,
        mut query: sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
        pool: &sqlx::PgPool,
    ) -> Result<Vec<O>, sqlx::Error>
    where
        O: Send + Unpin + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        for bind in &self.binds {
            query = query.bind(*bind);
        }
        let mut rows = query.fetch_all(pool).await?;
        if self.reverse_after_fetch {
            rows.reverse();
        }
        Ok(rows)
    }
}

/// The id bounds, newest first. A min_id page reads oldest first; `to_a_paginated_by_id_on`
/// marks it for reversal after the fetch, as upstream's `to_a_paginated_by_id` does.
fn bounded(
    column: &str,
    limit: i64,
    bounds: [(&str, Option<i64>); 2],
    order: &str,
    first_placeholder: usize,
) -> Page {
    let mut sql = String::new();
    let mut binds = Vec::new();
    let mut next = first_placeholder;
    for (operator, value) in bounds {
        if let Some(value) = value {
            sql.push_str(&format!(" AND {column} {operator} ${next}"));
            binds.push(value);
            next += 1;
        }
    }
    sql.push_str(&format!(" ORDER BY {column} {order} LIMIT ${next}"));
    binds.push(limit);
    Page {
        sql,
        binds,
        reverse_after_fetch: false,
    }
}

pub fn paginate_by_max_id_on(
    column: &str,
    limit: i64,
    max_id: Option<i64>,
    since_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    bounded(
        column,
        limit,
        [("<", max_id), (">", since_id)],
        "DESC",
        first_placeholder,
    )
}

pub fn paginate_by_min_id_on(
    column: &str,
    limit: i64,
    min_id: Option<i64>,
    max_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    bounded(
        column,
        limit,
        [(">", min_id), ("<", max_id)],
        "ASC",
        first_placeholder,
    )
}

pub fn to_a_paginated_by_id_on(
    column: &str,
    limit: i64,
    cursor: Cursor,
    first_placeholder: usize,
) -> Page {
    let (bounds, order) = cursor.bounds();
    Page {
        reverse_after_fetch: cursor.is_min_id_paged(),
        ..bounded(column, limit, bounds, order, first_placeholder)
    }
}

pub fn to_a_paginated_by_id(limit: i64, cursor: Cursor, first_placeholder: usize) -> Page {
    to_a_paginated_by_id_on("id", limit, cursor, first_placeholder)
}

pub fn paginate_by_max_id(
    limit: i64,
    max_id: Option<i64>,
    since_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    paginate_by_max_id_on("id", limit, max_id, since_id, first_placeholder)
}

pub fn paginate_by_min_id(
    limit: i64,
    min_id: Option<i64>,
    max_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    paginate_by_min_id_on("id", limit, min_id, max_id, first_placeholder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_id_paging_is_descending_and_binds_in_order() {
        let page = paginate_by_max_id(20, Some(100), Some(5), 1);
        assert_eq!(
            page.sql,
            " AND id < $1 AND id > $2 ORDER BY id DESC LIMIT $3"
        );
        assert_eq!(page.binds, vec![100, 5, 20]);
        assert!(!page.reverse_after_fetch);
    }

    #[test]
    fn min_id_paging_is_ascending() {
        let page = paginate_by_min_id(20, Some(5), Some(100), 1);
        assert_eq!(
            page.sql,
            " AND id > $1 AND id < $2 ORDER BY id ASC LIMIT $3"
        );
        assert_eq!(page.binds, vec![5, 100, 20]);
        assert!(!page.reverse_after_fetch);
    }

    #[test]
    fn absent_bounds_emit_no_condition_but_zero_is_a_real_cursor() {
        let none = paginate_by_max_id(20, None, None, 1);
        assert_eq!(none.sql, " ORDER BY id DESC LIMIT $1");
        assert_eq!(none.binds, vec![20]);

        let zero = paginate_by_max_id(20, Some(0), None, 1);
        assert_eq!(zero.sql, " AND id < $1 ORDER BY id DESC LIMIT $2");
        assert_eq!(zero.binds, vec![0, 20]);
    }

    #[test]
    fn min_id_wins_and_discards_since_id() {
        let cursor = Cursor::new(Some(100), Some(7), Some(5));
        let page = to_a_paginated_by_id(20, cursor, 1);
        assert_eq!(page.binds, vec![5, 100, 20]);
        assert!(page.reverse_after_fetch);
    }

    #[test]
    fn without_min_id_the_descending_branch_discards_it() {
        let cursor = Cursor::new(Some(100), Some(7), None);
        let page = to_a_paginated_by_id(20, cursor, 1);
        assert_eq!(page.binds, vec![100, 7, 20]);
        assert!(!page.reverse_after_fetch);
    }

    #[test]
    fn placeholders_continue_from_the_callers_binds() {
        let page = paginate_by_max_id(20, Some(100), None, 3);
        assert_eq!(page.sql, " AND id < $3 ORDER BY id DESC LIMIT $4");
    }
}
