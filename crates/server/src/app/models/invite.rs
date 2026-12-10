use chrono::{Duration, NaiveDateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;

pub const COMMENT_SIZE_LIMIT: usize = 420;

pub const ELIGIBLE_CODE_CHARACTERS: [char; 62] = [
    'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's',
    't', 'u', 'v', 'w', 'x', 'y', 'z', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L',
    'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '0', '1', '2', '3', '4',
    '5', '6', '7', '8', '9',
];

pub const HOMOGLYPHS: [char; 5] = ['0', '1', 'I', 'l', 'O'];

pub const VALID_CODE_CHARACTERS: [char; 57] = [
    'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't',
    'u', 'v', 'w', 'x', 'y', 'z', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'J', 'K', 'L', 'M', 'N',
    'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '2', '3', '4', '5', '6', '7', '8', '9',
];

pub const EXPIRATION_DURATIONS_SECONDS: [i64; 6] = [
    30 * 60,
    60 * 60,
    6 * 60 * 60,
    12 * 60 * 60,
    24 * 60 * 60,
    7 * 24 * 60 * 60,
];

pub const MAX_USES_COUNTS: [i64; 6] = [1, 5, 10, 25, 50, 100];

pub fn is_comment_valid(comment: Option<&str>) -> bool {
    comment.map_or(0, |value| value.chars().count()) <= COMMENT_SIZE_LIMIT
}

pub fn is_available(expires_at: Option<i64>, now: i64) -> bool {
    match expires_at {
        None => true,
        Some(expires_at) => expires_at >= now,
    }
}

pub fn valid_for_use(
    max_uses: Option<i64>,
    uses: i64,
    expired: bool,
    user_functional: Option<bool>,
) -> bool {
    let uses_available = match max_uses {
        None => true,
        Some(max_uses) => uses < max_uses,
    };

    uses_available && !expired && user_functional.unwrap_or(false)
}

pub fn bypass_approval(inviter_permissions: Option<i64>) -> bool {
    use crate::models::user_role::Privilege;
    inviter_permissions.is_some_and(|permissions| {
        permissions & (Privilege::Administrator.bit() | Privilege::InviteBypassApproval.bit()) != 0
    })
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Invite {
    pub id: i64,
    pub user_id: i64,
    pub code: String,
    pub autofollow: bool,
    pub comment: Option<String>,
    pub max_uses: Option<i32>,
    pub uses: i32,
    pub expires_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

const COLUMNS: &str = "id, user_id, code, autofollow, comment, max_uses, uses, \
                       expires_at, created_at, updated_at";

pub const MODEL_NAME: &str = "invite";

impl Invite {
    pub async fn bypasses_approval(&self, pool: &PgPool) -> AppResult<bool> {
        let everyone = crate::models::user_role::UserRoleRow::everyone(pool).await?;
        let permissions: Option<i64> = sqlx::query_scalar(
            "SELECT COALESCE(r.permissions, 0) | er.permissions FROM users u \
             LEFT JOIN user_roles r ON r.id = COALESCE(u.role_id, $2) \
             JOIN user_roles er ON er.id = $2 WHERE u.id = $1",
        )
        .bind(self.user_id)
        .bind(everyone.id)
        .fetch_optional(pool)
        .await?;
        Ok(bypass_approval(permissions))
    }

    pub async fn for_user(pool: &PgPool, user_id: i64) -> AppResult<Vec<Invite>> {
        let rows = sqlx::query_as::<_, Invite>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM invites WHERE user_id = $1 ORDER BY id DESC"
        )))
        .bind(user_id)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn find_by_code(pool: &PgPool, code: &str) -> AppResult<Option<Invite>> {
        let row = sqlx::query_as::<_, Invite>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM invites WHERE code = $1"
        )))
        .bind(code)
        .fetch_optional(pool)
        .await?;
        Ok(row)
    }

    pub async fn available(pool: &PgPool) -> AppResult<Vec<Invite>> {
        let rows = sqlx::query_as::<_, Invite>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM invites \
             WHERE expires_at IS NULL OR expires_at >= (now() AT TIME ZONE 'UTC') \
             ORDER BY id"
        )))
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn create(
        pool: &PgPool,
        user_id: i64,
        autofollow: bool,
        comment: Option<&str>,
        max_uses: Option<i32>,
        expires_in: Option<i64>,
    ) -> AppResult<Invite> {
        if !is_comment_valid(comment) {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "comment", "too_long",
                )
                .counting(COMMENT_SIZE_LIMIT as i64),
            ]));
        }

        let expires_at = expires_in.map(|secs| Utc::now().naive_utc() + Duration::seconds(secs));
        let code = Self::generate_unique_code(pool).await?;

        let row = sqlx::query_as::<_, Invite>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO invites \
                (user_id, code, autofollow, comment, max_uses, uses, expires_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, 0, $6, now(), now()) \
             RETURNING {COLUMNS}"
        )))
        .bind(user_id)
        .bind(&code)
        .bind(autofollow)
        .bind(comment)
        .bind(max_uses)
        .bind(expires_at)
        .fetch_one(pool)
        .await?;
        Ok(row)
    }

    pub fn expired(&self, now: NaiveDateTime) -> bool {
        matches!(self.expires_at, Some(at) if at < now)
    }

    pub async fn expire_for_user(pool: &PgPool, id: i64, user_id: i64) -> AppResult<bool> {
        let result = sqlx::query(
            "UPDATE invites SET expires_at = (now() AT TIME ZONE 'UTC'), \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 AND user_id = $2",
        )
        .bind(id)
        .bind(user_id)
        .execute(pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn generate_unique_code(pool: &PgPool) -> AppResult<String> {
        loop {
            let code = sample_code();
            if Self::find_by_code(pool, &code).await?.is_none() {
                return Ok(code);
            }
        }
    }
}

fn sample_code() -> String {
    let mut pool = VALID_CODE_CHARACTERS;
    let len = pool.len();
    for i in 0..8 {
        let j = i + crate::vendor::secure_random::uniform_below((len - i) as u64) as usize;
        pool.swap(i, j);
    }
    pool[..8].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_code_characters_is_eligible_minus_homoglyphs_in_order() {
        let expected: Vec<char> = ELIGIBLE_CODE_CHARACTERS
            .into_iter()
            .filter(|c| !HOMOGLYPHS.contains(c))
            .collect();
        assert_eq!(VALID_CODE_CHARACTERS.to_vec(), expected);
        assert_eq!(VALID_CODE_CHARACTERS.len(), 57);
    }

    #[test]
    fn comment_length_boundary_is_420_codepoints() {
        assert!(is_comment_valid(None));
        assert!(is_comment_valid(Some("")));
        assert!(is_comment_valid(Some(&"a".repeat(420))));
        assert!(!is_comment_valid(Some(&"a".repeat(421))));

        let combining = "e\u{0301}";
        assert!(is_comment_valid(Some(&combining.repeat(210))));
        assert!(!is_comment_valid(Some(&(combining.repeat(210) + "x"))));
    }

    #[test]
    fn is_available_covers_nil_and_the_boundary() {
        assert!(is_available(None, 1_000));
        assert!(is_available(Some(1_000), 1_000));
        assert!(is_available(Some(1_001), 1_000));
        assert!(!is_available(Some(999), 1_000));
    }

    #[test]
    fn valid_for_use_requires_every_condition() {
        assert!(valid_for_use(None, 0, false, Some(true)));
        assert!(valid_for_use(Some(5), 4, false, Some(true)));
        assert!(!valid_for_use(Some(5), 5, false, Some(true)));
        assert!(!valid_for_use(Some(5), 6, false, Some(true)));
        assert!(!valid_for_use(None, 0, true, Some(true)));
        assert!(!valid_for_use(None, 0, false, Some(false)));
        assert!(!valid_for_use(None, 0, false, None));
    }

    #[test]
    fn sample_code_is_eight_distinct_valid_characters() {
        for _ in 0..1_000 {
            let code = sample_code();
            assert_eq!(code.chars().count(), 8);
            let mut chars: Vec<char> = code.chars().collect();
            for c in &chars {
                assert!(VALID_CODE_CHARACTERS.contains(c), "code char {c} not valid");
            }
            chars.sort_unstable();
            chars.dedup();
            assert_eq!(chars.len(), 8, "Array#sample(8) draws WITHOUT replacement");
        }
    }
}
