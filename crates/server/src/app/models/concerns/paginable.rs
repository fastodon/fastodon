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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub sql: String,
    pub binds: Vec<i64>,
    pub reverse_after_fetch: bool,
}

pub fn paginate_by_max_id_on(
    column: &str,
    limit: i64,
    max_id: Option<i64>,
    since_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    let mut sql = String::new();
    let mut binds = Vec::new();
    let mut next = first_placeholder;

    if let Some(max_id) = max_id {
        sql.push_str(&format!(" AND {column} < ${next}"));
        binds.push(max_id);
        next += 1;
    }
    if let Some(since_id) = since_id {
        sql.push_str(&format!(" AND {column} > ${next}"));
        binds.push(since_id);
        next += 1;
    }
    sql.push_str(&format!(" ORDER BY {column} DESC LIMIT ${next}"));
    binds.push(limit);

    Page {
        sql,
        binds,
        reverse_after_fetch: false,
    }
}

pub fn paginate_by_min_id_on(
    column: &str,
    limit: i64,
    min_id: Option<i64>,
    max_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    let mut sql = String::new();
    let mut binds = Vec::new();
    let mut next = first_placeholder;

    if let Some(min_id) = min_id {
        sql.push_str(&format!(" AND {column} > ${next}"));
        binds.push(min_id);
        next += 1;
    }
    if let Some(max_id) = max_id {
        sql.push_str(&format!(" AND {column} < ${next}"));
        binds.push(max_id);
        next += 1;
    }
    sql.push_str(&format!(" ORDER BY {column} ASC LIMIT ${next}"));
    binds.push(limit);

    Page {
        sql,
        binds,
        reverse_after_fetch: true,
    }
}

pub fn to_a_paginated_by_id_on(
    column: &str,
    limit: i64,
    cursor: Cursor,
    first_placeholder: usize,
) -> Page {
    if cursor.is_min_id_paged() {
        paginate_by_min_id_on(
            column,
            limit,
            cursor.min_id,
            cursor.max_id,
            first_placeholder,
        )
    } else {
        paginate_by_max_id_on(
            column,
            limit,
            cursor.max_id,
            cursor.since_id,
            first_placeholder,
        )
    }
}

pub fn paginate_by_max_id(
    limit: i64,
    max_id: Option<i64>,
    since_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    let mut sql = String::new();
    let mut binds = Vec::new();
    let mut next = first_placeholder;

    if let Some(max_id) = max_id {
        sql.push_str(&format!(" AND id < ${next}"));
        binds.push(max_id);
        next += 1;
    }
    if let Some(since_id) = since_id {
        sql.push_str(&format!(" AND id > ${next}"));
        binds.push(since_id);
        next += 1;
    }
    sql.push_str(&format!(" ORDER BY id DESC LIMIT ${next}"));
    binds.push(limit);

    Page {
        sql,
        binds,
        reverse_after_fetch: false,
    }
}

pub fn paginate_by_min_id(
    limit: i64,
    min_id: Option<i64>,
    max_id: Option<i64>,
    first_placeholder: usize,
) -> Page {
    let mut sql = String::new();
    let mut binds = Vec::new();
    let mut next = first_placeholder;

    if let Some(min_id) = min_id {
        sql.push_str(&format!(" AND id > ${next}"));
        binds.push(min_id);
        next += 1;
    }
    if let Some(max_id) = max_id {
        sql.push_str(&format!(" AND id < ${next}"));
        binds.push(max_id);
        next += 1;
    }
    sql.push_str(&format!(" ORDER BY id ASC LIMIT ${next}"));
    binds.push(limit);

    Page {
        sql,
        binds,
        reverse_after_fetch: true,
    }
}

pub fn to_a_paginated_by_id(limit: i64, cursor: Cursor, first_placeholder: usize) -> Page {
    if cursor.is_min_id_paged() {
        paginate_by_min_id(limit, cursor.min_id, cursor.max_id, first_placeholder)
    } else {
        paginate_by_max_id(limit, cursor.max_id, cursor.since_id, first_placeholder)
    }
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
    fn min_id_paging_reorders_ascending_and_reverses() {
        let page = paginate_by_min_id(20, Some(5), Some(100), 1);
        assert_eq!(
            page.sql,
            " AND id > $1 AND id < $2 ORDER BY id ASC LIMIT $3"
        );
        assert_eq!(page.binds, vec![5, 100, 20]);
        assert!(page.reverse_after_fetch);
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
