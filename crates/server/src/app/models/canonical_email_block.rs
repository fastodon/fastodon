use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::canonical_email::canonicalize_email;
use crate::models::paginable;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CanonicalEmailBlock {
    pub id: i64,
    pub canonical_email_hash: String,
    pub reference_account_id: Option<i64>,
}

const COLUMNS: &str = "id, canonical_email_hash, reference_account_id";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    HashBlank,
    HashTaken,
}

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        let kind = match self {
            Self::HashBlank => "blank",
            Self::HashTaken => "taken",
        };
        crate::app::lib::validation_error_formatter::Entry::new(
            "canonical_email_block",
            "canonical_email_hash",
            kind,
        )
    }
}

pub fn digest(value: &str) -> String {
    crate::vendor::sha256_hex(value)
}

pub fn digest_for(email: &str) -> String {
    digest(&canonicalize_email(email))
}

impl CanonicalEmailBlock {
    pub fn to_log_human_identifier(&self) -> &str {
        &self.canonical_email_hash
    }
}

pub async fn matching_email(pool: &PgPool, email: &str) -> AppResult<Vec<CanonicalEmailBlock>> {
    Ok(
        sqlx::query_as::<_, CanonicalEmailBlock>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM canonical_email_blocks WHERE canonical_email_hash = $1 ORDER BY id"
    )))
        .bind(digest_for(email))
        .fetch_all(pool)
        .await?,
    )
}

pub async fn is_blocked(pool: &PgPool, email: &str) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM canonical_email_blocks WHERE canonical_email_hash = $1)",
    )
    .bind(digest_for(email))
    .fetch_one(pool)
    .await?)
}

pub async fn find(pool: &PgPool, id: i64) -> AppResult<CanonicalEmailBlock> {
    crate::models::application_record::find(pool, "canonical_email_blocks", COLUMNS, id).await
}

pub async fn create(
    pool: &PgPool,
    email: &str,
    reference_account_id: Option<i64>,
) -> AppResult<Result<CanonicalEmailBlock, Error>> {
    create_with_hash_and_reference(pool, &digest_for(email), reference_account_id).await
}

pub async fn create_with_hash(
    pool: &PgPool,
    canonical_email_hash: &str,
) -> AppResult<Result<CanonicalEmailBlock, Error>> {
    create_with_hash_and_reference(pool, canonical_email_hash, None).await
}

async fn create_with_hash_and_reference(
    pool: &PgPool,
    canonical_email_hash: &str,
    reference_account_id: Option<i64>,
) -> AppResult<Result<CanonicalEmailBlock, Error>> {
    let hash = canonical_email_hash.to_owned();
    if is_blank(&hash) {
        return Ok(Err(Error::HashBlank));
    }
    let inserted = sqlx::query_as::<_, CanonicalEmailBlock>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO canonical_email_blocks \
           (canonical_email_hash, reference_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now()) \
         ON CONFLICT (canonical_email_hash) DO NOTHING RETURNING {COLUMNS}"
    )))
    .bind(&hash)
    .bind(reference_account_id)
    .fetch_optional(pool)
    .await?;
    Ok(inserted.ok_or(Error::HashTaken))
}

pub async fn delete_for_reference_account(pool: &PgPool, account_id: i64) -> AppResult<u64> {
    Ok(
        sqlx::query("DELETE FROM canonical_email_blocks WHERE reference_account_id = $1")
            .bind(account_id)
            .execute(pool)
            .await?
            .rows_affected(),
    )
}

pub async fn destroy_matching_email(pool: &PgPool, email: &str) -> AppResult<u64> {
    Ok(
        sqlx::query("DELETE FROM canonical_email_blocks WHERE canonical_email_hash = $1")
            .bind(digest_for(email))
            .execute(pool)
            .await?
            .rows_affected(),
    )
}

pub async fn paginated_by_id(
    pool: &PgPool,
    limit: i64,
    cursor: paginable::Cursor,
) -> AppResult<Vec<CanonicalEmailBlock>> {
    let page = paginable::to_a_paginated_by_id(limit, cursor, 1);
    let sql = format!(
        "SELECT {COLUMNS} FROM canonical_email_blocks WHERE TRUE{}",
        page.sql
    );
    let rows = page
        .fetch_all(
            sqlx::query_as::<_, CanonicalEmailBlock>(sqlx::AssertSqlSafe(&*sql)),
            pool,
        )
        .await?;
    Ok(rows)
}

pub async fn destroy(pool: &PgPool, id: i64) -> AppResult<bool> {
    Ok(
        sqlx::query("DELETE FROM canonical_email_blocks WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await?
            .rows_affected()
            > 0,
    )
}

/// `log_action(action, target)`: the target's class, id and `to_log_human_identifier`.
impl From<&CanonicalEmailBlock> for crate::models::admin_action_log::LogTarget {
    fn from(record: &CanonicalEmailBlock) -> Self {
        Self::new(
            "CanonicalEmailBlock",
            record.id,
            record.to_log_human_identifier(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_is_of_the_canonical_form() {
        let expected = digest_for("foobar@gmail.com");
        for variant in [
            "FooBar@Gmail.com",
            "foo.bar@gmail.com",
            "foobar+tag@gmail.com",
            "F.o.o.B.a.r+anything@GMAIL.COM",
        ] {
            assert_eq!(digest_for(variant), expected, "{variant}");
        }
        assert_ne!(digest_for("foobar@gmail.example"), expected);
    }

    #[test]
    fn sha256_matches_the_reference_vector() {
        assert_eq!(
            digest(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
