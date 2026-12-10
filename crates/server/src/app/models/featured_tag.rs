use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};
use crate::models::tag::TagRow;

pub const LIMIT: i64 = 10;

pub const COLUMNS: &str = "id, account_id, tag_id, name, statuses_count, last_status_at, \
                           created_at, updated_at";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct FeaturedTag {
    pub id: i64,
    pub account_id: i64,
    pub tag_id: i64,
    pub name: Option<String>,
    pub statuses_count: i64,
    pub last_status_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    NameInvalid,
    TagTaken,
    Limit,
}

pub const MODEL_NAME: &str = "featured_tag";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::NameBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "blank")
            }
            Self::NameInvalid => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "name", "invalid",
            ),
            Self::TagTaken => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "tag", "taken")
            }
            Self::Limit => crate::app::lib::validation_error_formatter::Entry::base_message(
                MODEL_NAME,
                "featured_tags.errors.limit",
            ),
        }
    }
}

pub fn normalize_name(name: &str) -> String {
    let stripped = crate::vendor::ruby_string::strip(name);
    stripped.strip_prefix('#').unwrap_or(stripped).to_owned()
}

pub fn validate_on_create(
    name: Option<&str>,
    tag_id: Option<i64>,
    already_featured: bool,
    featured_count: i64,
    account_is_local: bool,
) -> Vec<Error> {
    let mut errors = Vec::new();

    if tag_id.is_none() && crate::vendor::ruby_string::is_nil_or_blank(name) {
        errors.push(Error::NameBlank);
    }
    if !crate::vendor::ruby_string::is_nil_or_blank(name)
        && !crate::models::tag::matches_name_pattern(name.unwrap_or_default())
    {
        errors.push(Error::NameInvalid);
    }
    if already_featured {
        errors.push(Error::TagTaken);
    }
    if account_is_local && featured_count >= LIMIT {
        errors.push(Error::Limit);
    }

    errors
}

pub fn validation_error(errors: &[Error]) -> Option<AppError> {
    crate::app::lib::validation_error_formatter::validation_if_any(errors)
}

impl FeaturedTag {
    pub fn sign(&self) -> bool {
        true
    }

    pub fn display_name(&self, tag: &TagRow) -> String {
        match &self.name {
            Some(name) => name.clone(),
            None => tag.display_name().to_owned(),
        }
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM featured_tags WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM featured_tags WHERE account_id = $1 ORDER BY id ASC"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn for_account_by_statuses_count(
        pool: &PgPool,
        account_id: i64,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM featured_tags WHERE account_id = $1 \
             ORDER BY statuses_count DESC"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn find_for_account(pool: &PgPool, account_id: i64, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM featured_tags WHERE account_id = $1 AND id = $2"
        )))
        .bind(account_id)
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn by_name(pool: &PgPool, account_id: i64, name: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(
            "SELECT featured_tags.id, featured_tags.account_id, featured_tags.tag_id, \
                    featured_tags.name, featured_tags.statuses_count, \
                    featured_tags.last_status_at, featured_tags.created_at, \
                    featured_tags.updated_at \
             FROM featured_tags JOIN tags ON tags.id = featured_tags.tag_id \
             WHERE featured_tags.account_id = $1 AND tags.name = $2",
        )
        .bind(account_id)
        .bind(name)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn count_for_account(pool: &PgPool, account_id: i64) -> AppResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM featured_tags WHERE account_id = $1")
                .bind(account_id)
                .fetch_one(pool)
                .await?,
        )
    }

    pub async fn create(pool: &PgPool, account_id: i64, name: &str) -> AppResult<Self> {
        let normalized = normalize_name(name);
        let requested = if normalized.is_empty() {
            None
        } else {
            Some(normalized.as_str())
        };

        let tag = match requested {
            Some(name) => TagRow::find_or_create_by_names(pool, &[name])
                .await?
                .into_iter()
                .next(),
            None => None,
        };

        Self::create_resolved(pool, account_id, tag.as_ref(), requested).await
    }

    pub async fn create_indexed(
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        account_id: i64,
        name: &str,
    ) -> AppResult<Self> {
        let normalized = normalize_name(name);
        let requested = if normalized.is_empty() {
            None
        } else {
            Some(normalized.as_str())
        };
        let tag = match requested {
            Some(name) => TagRow::find_or_create_by_names_indexed(pool, redis, &[name])
                .await?
                .into_iter()
                .next(),
            None => None,
        };
        Self::create_resolved(pool, account_id, tag.as_ref(), requested).await
    }

    pub async fn create_for_tag(pool: &PgPool, account_id: i64, tag: &TagRow) -> AppResult<Self> {
        Self::create_resolved(pool, account_id, Some(tag), None).await
    }

    async fn create_resolved(
        pool: &PgPool,
        account_id: i64,
        tag: Option<&TagRow>,
        requested: Option<&str>,
    ) -> AppResult<Self> {
        let account = crate::models::account::find(pool, account_id).await?;

        let already_featured = match tag {
            Some(tag) => Self::find_by_pair(pool, account_id, tag.id)
                .await?
                .is_some(),
            None => false,
        };
        let featured_count = Self::count_for_account(pool, account_id).await?;

        let errors = validate_on_create(
            requested,
            tag.map(|tag| tag.id),
            already_featured,
            featured_count,
            account.is_local(),
        );
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }
        let Some(tag) = tag else {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                Error::NameBlank.entry(),
            ]));
        };

        let (statuses_count, last_status_at) =
            visible_tagged_account_statuses(pool, account_id, tag.id, None).await?;

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO featured_tags \
             (account_id, tag_id, name, statuses_count, last_status_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(tag.id)
        .bind(requested)
        .bind(statuses_count)
        .bind(last_status_at)
        .fetch_one(pool)
        .await?)
    }

    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        tag_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM featured_tags WHERE account_id = $1 AND tag_id = $2"
        )))
        .bind(account_id)
        .bind(tag_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn increment(&self, pool: &PgPool, timestamp: NaiveDateTime) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE featured_tags SET statuses_count = $2, last_status_at = $3, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(self.statuses_count + 1)
        .bind(timestamp)
        .fetch_one(pool)
        .await?)
    }

    pub async fn decrement(
        &self,
        pool: &PgPool,
        deleted_status_id: i64,
        deleted_status_created_at: NaiveDateTime,
    ) -> AppResult<Self> {
        if self.statuses_count <= 1 {
            return self.write(pool, 0, None).await;
        }

        if self
            .last_status_at
            .is_some_and(|last| last > deleted_status_created_at)
        {
            return self.write_count_only(pool, self.statuses_count - 1).await;
        }

        let (_, last_status_at) = visible_tagged_account_statuses(
            pool,
            self.account_id,
            self.tag_id,
            Some(deleted_status_id),
        )
        .await?;

        self.write(pool, self.statuses_count - 1, last_status_at)
            .await
    }

    async fn write(
        &self,
        pool: &PgPool,
        statuses_count: i64,
        last_status_at: Option<NaiveDateTime>,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE featured_tags SET statuses_count = $2, last_status_at = $3, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(statuses_count)
        .bind(last_status_at)
        .fetch_one(pool)
        .await?)
    }

    async fn write_count_only(&self, pool: &PgPool, statuses_count: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE featured_tags SET statuses_count = $2, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(statuses_count)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM featured_tags WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

pub async fn visible_tagged_account_statuses(
    pool: &PgPool,
    account_id: i64,
    tag_id: i64,
    below_status_id: Option<i64>,
) -> AppResult<(i64, Option<NaiveDateTime>)> {
    let bound = match below_status_id {
        Some(_) => " AND statuses.id < $3",
        None => "",
    };
    let sql = format!(
        "SELECT COUNT(*), \
                (SELECT statuses.created_at FROM statuses \
                 JOIN statuses_tags ON statuses_tags.status_id = statuses.id \
                 WHERE statuses.account_id = $1 AND statuses_tags.tag_id = $2 \
                   AND statuses.deleted_at IS NULL AND statuses.visibility IN (0, 1){bound} \
                 ORDER BY statuses.id DESC LIMIT 1) \
         FROM statuses JOIN statuses_tags ON statuses_tags.status_id = statuses.id \
         WHERE statuses.account_id = $1 AND statuses_tags.tag_id = $2 \
           AND statuses.deleted_at IS NULL AND statuses.visibility IN (0, 1){bound}"
    );

    let mut query = sqlx::query_as::<_, (i64, Option<NaiveDateTime>)>(sqlx::AssertSqlSafe(&*sql))
        .bind(account_id)
        .bind(tag_id);
    if let Some(status_id) = below_status_id {
        query = query.bind(status_id);
    }
    Ok(query.fetch_one(pool).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_normalizer_strips_then_drops_one_leading_hash() {
        assert_eq!(normalize_name("  #Foo  "), "Foo");
        assert_eq!(normalize_name("Foo"), "Foo");
        assert_eq!(normalize_name("##Foo"), "#Foo");
        assert_eq!(normalize_name("   "), "");
        assert_eq!(normalize_name("#"), "");
    }

    #[test]
    fn a_blank_name_is_only_required_when_no_tag_was_resolved() {
        assert_eq!(
            validate_on_create(None, None, false, 0, true),
            vec![Error::NameBlank]
        );
        assert_eq!(
            validate_on_create(None, Some(7), false, 0, true),
            Vec::new(),
            "an existing tag_id makes the name optional"
        );
    }

    #[test]
    fn the_format_check_allows_blank_but_rejects_a_bad_name() {
        assert_eq!(
            validate_on_create(Some(""), Some(7), false, 0, true),
            Vec::new()
        );
        assert_eq!(
            validate_on_create(Some("not a tag"), Some(7), false, 0, true),
            vec![Error::NameInvalid]
        );
        assert_eq!(
            validate_on_create(Some("valid_tag"), Some(7), false, 0, true),
            Vec::new()
        );
    }

    #[test]
    fn the_limit_is_local_only_and_inclusive() {
        assert_eq!(
            validate_on_create(Some("tag"), Some(7), false, LIMIT, true),
            vec![Error::Limit]
        );
        assert_eq!(
            validate_on_create(Some("tag"), Some(7), false, LIMIT, false),
            Vec::new(),
            "a remote account is never held to the featured-tag limit"
        );
        assert_eq!(
            validate_on_create(Some("tag"), Some(7), false, LIMIT - 1, true),
            Vec::new()
        );
    }

    #[test]
    fn a_duplicate_tag_for_the_same_account_is_reported() {
        assert_eq!(
            validate_on_create(Some("tag"), Some(7), true, 0, true),
            vec![Error::TagTaken]
        );
    }
}
