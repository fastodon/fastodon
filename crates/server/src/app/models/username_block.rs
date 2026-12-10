use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct UsernameBlock {
    pub id: i64,
    pub username: String,
    pub normalized_username: String,
    pub exact: bool,
    pub allow_with_approval: bool,
}

const COLUMNS: &str = "id, username, normalized_username, exact, allow_with_approval";

pub const HOMOGLYPHS: [(char, char); 9] = [
    ('1', 'i'),
    ('2', 'z'),
    ('3', 'e'),
    ('4', 'a'),
    ('5', 's'),
    ('7', 't'),
    ('8', 'b'),
    ('9', 'g'),
    ('0', 'o'),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    UsernameBlank,
    UsernameTaken,
}

pub fn normalize(value: &str) -> String {
    crate::vendor::ruby_string::downcase(value)
        .chars()
        .map(|c| {
            HOMOGLYPHS
                .iter()
                .find(|(from, _)| *from == c)
                .map_or(c, |(_, to)| *to)
        })
        .collect()
}

impl UsernameBlock {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM username_blocks WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(crate::error::AppError::NotFound)
    }

    pub fn comparison(&self) -> &'static str {
        if self.exact {
            "equals"
        } else {
            "contains"
        }
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.username
    }
}

pub fn exact_from_comparison(value: &str) -> bool {
    value == "equals"
}

pub fn row_matches(row: &UsernameBlock, normalized_candidate: &str) -> bool {
    if row.exact {
        row.normalized_username == normalized_candidate
    } else {
        ilike_contains(normalized_candidate, &row.normalized_username)
    }
}

fn ilike_contains(subject: &str, pattern: &str) -> bool {
    let subject: Vec<char> = subject.to_lowercase().chars().collect();
    let pattern: Vec<char> = format!("%{}%", pattern.to_lowercase()).chars().collect();
    like_match(&subject, 0, &pattern, 0)
}

fn like_match(subject: &[char], mut si: usize, pattern: &[char], mut pi: usize) -> bool {
    while pi < pattern.len() {
        match pattern[pi] {
            '%' => {
                while pi < pattern.len() && pattern[pi] == '%' {
                    pi += 1;
                }
                if pi == pattern.len() {
                    return true;
                }
                for split in si..=subject.len() {
                    if like_match(subject, split, pattern, pi) {
                        return true;
                    }
                }
                return false;
            }
            '_' => {
                if si == subject.len() {
                    return false;
                }
                si += 1;
                pi += 1;
            }
            '\\' if pi + 1 < pattern.len() => {
                if si == subject.len() || subject[si] != pattern[pi + 1] {
                    return false;
                }
                si += 1;
                pi += 2;
            }
            literal => {
                if si == subject.len() || subject[si] != literal {
                    return false;
                }
                si += 1;
                pi += 1;
            }
        }
    }
    si == subject.len()
}

pub async fn matches(pool: &PgPool, username: &str, allow_with_approval: bool) -> AppResult<bool> {
    let normalized = normalize(username);
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM username_blocks \
         WHERE (exact = TRUE AND normalized_username = $1 \
             OR exact = FALSE AND $1 ILIKE '%' || normalized_username || '%') \
           AND allow_with_approval = $2)",
    )
    .bind(&normalized)
    .bind(allow_with_approval)
    .fetch_one(pool)
    .await?)
}

pub async fn matching(
    pool: &PgPool,
    username: &str,
    allow_with_approval: bool,
) -> AppResult<Vec<UsernameBlock>> {
    let normalized = normalize(username);
    Ok(
        sqlx::query_as::<_, UsernameBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM username_blocks \
         WHERE (exact = TRUE AND normalized_username = $1 \
             OR exact = FALSE AND $1 ILIKE '%' || normalized_username || '%') \
           AND allow_with_approval = $2 ORDER BY id"
        )))
        .bind(&normalized)
        .bind(allow_with_approval)
        .fetch_all(pool)
        .await?,
    )
}

pub async fn create(
    pool: &PgPool,
    username: &str,
    exact: bool,
    allow_with_approval: bool,
) -> AppResult<Result<UsernameBlock, Error>> {
    if is_blank(username) {
        return Ok(Err(Error::UsernameBlank));
    }
    let inserted = sqlx::query_as::<_, UsernameBlock>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO username_blocks (username, normalized_username, exact, allow_with_approval, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, now(), now()) \
         ON CONFLICT (lower((username)::text)) DO NOTHING RETURNING {COLUMNS}"
    )))
    .bind(username)
    .bind(normalize(username))
    .bind(exact)
    .bind(allow_with_approval)
    .fetch_optional(pool)
    .await?;
    match inserted {
        Some(row) => Ok(Ok(row)),
        None => Ok(Err(Error::UsernameTaken)),
    }
}

pub async fn order_by_username(pool: &PgPool) -> AppResult<Vec<UsernameBlock>> {
    Ok(
        sqlx::query_as::<_, UsernameBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM username_blocks ORDER BY username ASC"
        )))
        .fetch_all(pool)
        .await?,
    )
}

pub async fn update(
    pool: &PgPool,
    id: i64,
    username: &str,
    exact: bool,
    allow_with_approval: bool,
) -> AppResult<Result<UsernameBlock, Error>> {
    if is_blank(username) {
        return Ok(Err(Error::UsernameBlank));
    }
    let updated = sqlx::query_as::<_, UsernameBlock>(sqlx::AssertSqlSafe(format!(
        "UPDATE username_blocks SET username = $2, normalized_username = $3, exact = $4, \
         allow_with_approval = $5, updated_at = now() WHERE id = $1 \
         AND NOT EXISTS (SELECT 1 FROM username_blocks other \
         WHERE other.id <> $1 AND lower(other.username) = lower($2)) \
         RETURNING {COLUMNS}"
    )))
    .bind(id)
    .bind(username)
    .bind(normalize(username))
    .bind(exact)
    .bind(allow_with_approval)
    .fetch_optional(pool)
    .await?;
    match updated {
        Some(row) => Ok(Ok(row)),
        None => Ok(Err(Error::UsernameTaken)),
    }
}

pub async fn destroy(pool: &PgPool, id: i64) -> AppResult<bool> {
    Ok(sqlx::query("DELETE FROM username_blocks WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homoglyphs_are_substituted_after_downcasing() {
        assert_eq!(normalize("Ab1"), "abi");
        assert_eq!(normalize("M0D3R4T0R"), "moderator");
        assert_eq!(normalize("a6b"), "a6b");
    }

    #[test]
    fn the_pattern_is_the_stored_value_not_the_candidate() {
        let row = UsernameBlock {
            id: 1,
            username: "admin".into(),
            normalized_username: "admin".into(),
            exact: false,
            allow_with_approval: false,
        };
        assert!(row_matches(&row, "xadminx"));
        assert!(!row_matches(&row, "adm"));
    }

    #[test]
    fn an_exact_rule_is_an_equality() {
        let row = UsernameBlock {
            id: 1,
            username: "admin".into(),
            normalized_username: "admin".into(),
            exact: true,
            allow_with_approval: false,
        };
        assert!(row_matches(&row, "admin"));
        assert!(!row_matches(&row, "xadminx"));
    }

    #[test]
    fn stored_wildcards_are_wildcards() {
        let row = UsernameBlock {
            id: 1,
            username: "a_c".into(),
            normalized_username: "a_c".into(),
            exact: false,
            allow_with_approval: false,
        };
        assert!(row_matches(&row, "abc"));
        assert!(!row_matches(&row, "ac"));
    }

    #[test]
    fn comparison_round_trips() {
        assert!(exact_from_comparison("equals"));
        assert!(!exact_from_comparison("contains"));
        assert!(!exact_from_comparison(""));
    }
}
