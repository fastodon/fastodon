use crate::vendor::ruby_string::is_blank;
use std::collections::HashSet;
use std::sync::OnceLock;

use chrono::NaiveDateTime;
use regex::Regex;
use sqlx::PgPool;

use crate::app::lib::hashtag_normalizer;
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};
use crate::vendor::posix;

pub const RECENT_STATUS_LIMIT: usize = 1000;

pub use crate::app::lib::hashtag_normalizer::HASHTAG_SEPARATORS;

fn name_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();

    RE.get_or_init(|| {
        let word = posix::word_class();
        let alpha = posix::alpha_class();
        let separators: String = HASHTAG_SEPARATORS
            .chars()
            .map(|c| format!("\\u{{{:x}}}", c as u32))
            .collect();

        Regex::new(&format!(
            "\\A(([{word}_][{word}{separators}]*[{alpha}{separators}][{word}{separators}]*[{word}_])|([{word}_]*[{alpha}][{word}_]*))\\z"
        ))
        .expect("hashtag name regex is valid")
    })
}

pub fn matches_name_pattern(value: &str) -> bool {
    name_regex().is_match(value)
}

pub fn normalize_name(value: &str) -> String {
    hashtag_normalizer::normalize(value)
}

pub fn normalize_display_name(value: &str) -> String {
    value
        .chars()
        .filter(|&c| !hashtag_normalizer::is_invalid_hashtag_char(c))
        .collect()
}

pub fn casecmp_equal(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NameTooLong,
    NameBlank,
    NameFormat,
    DisplayNameFormat,
    NameChanged,
    DisplayNameChanged,
}

pub const MODEL_NAME: &str = "tag";

pub const HASHTAG_LENGTH_LIMIT: usize = 512;

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::NameTooLong => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "name", "too_long",
            )
            .counting(HASHTAG_LENGTH_LIMIT as i64),
            Self::NameBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "blank")
            }
            Self::NameFormat => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "name", "invalid",
            ),
            Self::DisplayNameFormat => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "display_name",
                "invalid",
            ),
            Self::NameChanged => crate::app::lib::validation_error_formatter::Entry::key(
                MODEL_NAME,
                "name",
                "tags.does_not_match_previous_name",
            ),
            Self::DisplayNameChanged => crate::app::lib::validation_error_formatter::Entry::key(
                MODEL_NAME,
                "display_name",
                "tags.does_not_match_previous_name",
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tag {
    pub name: String,
    pub display_name: Option<String>,
    pub usable: Option<bool>,
    pub listable: Option<bool>,
    pub trendable: Option<bool>,
    pub reviewed_at: Option<i64>,
    pub requested_review_at: Option<i64>,
    pub max_score_at: Option<i64>,
}

impl Tag {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn to_param(&self) -> &str {
        &self.name
    }

    pub fn display_name(&self) -> &str {
        match &self.display_name {
            Some(display) => display,
            None => &self.name,
        }
    }

    pub fn formatted_name(&self) -> String {
        format!("#{}", self.display_name())
    }

    pub fn is_usable(&self) -> bool {
        self.usable.unwrap_or(true)
    }

    pub fn is_listable(&self) -> bool {
        self.listable.unwrap_or(true)
    }

    pub fn is_trendable(&self, trendable_by_default: bool) -> bool {
        self.trendable.unwrap_or(trendable_by_default)
    }

    pub fn requires_review(&self) -> bool {
        crate::models::reviewable::requires_review(self.reviewed_at)
    }

    pub fn is_reviewed(&self) -> bool {
        crate::models::reviewable::is_reviewed(self.reviewed_at)
    }

    pub fn requested_review(&self) -> bool {
        crate::models::reviewable::requested_review(self.requested_review_at)
    }

    pub fn requires_review_notification(&self) -> bool {
        crate::models::reviewable::requires_review_notification(
            self.reviewed_at,
            self.requested_review_at,
        )
    }

    pub fn is_decaying(&self, now: i64, max_score_cooldown: i64) -> bool {
        const ONE_DAY: i64 = 24 * 60 * 60;

        self.max_score_at
            .is_some_and(|at| at >= now - max_score_cooldown && at < now - ONE_DAY)
    }

    pub fn validate(&self) -> Vec<Error> {
        let mut errors = Vec::new();

        if is_blank(&self.name) {
            errors.push(Error::NameBlank);
        } else if !matches_name_pattern(&self.name) {
            errors.push(Error::NameFormat);
        }

        if let Some(display) = &self.display_name {
            if !matches_name_pattern(display) {
                errors.push(Error::DisplayNameFormat);
            }
        }

        errors
    }

    pub fn validate_name_change(&self, name_was: &str) -> Option<Error> {
        (!casecmp_equal(name_was, &self.name)).then_some(Error::NameChanged)
    }

    pub fn validate_display_name_change(&self) -> Option<Error> {
        let normalized = normalize_name(self.display_name());

        (!casecmp_equal(&normalized, &self.name)).then_some(Error::DisplayNameChanged)
    }
}

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct TagRow {
    pub id: i64,
    pub display_name: Option<String>,
    pub last_status_at: Option<NaiveDateTime>,
    pub listable: Option<bool>,
    pub max_score: Option<f64>,
    pub max_score_at: Option<NaiveDateTime>,
    pub name: String,
    pub requested_review_at: Option<NaiveDateTime>,
    pub reviewed_at: Option<NaiveDateTime>,
    pub trendable: Option<bool>,
    pub usable: Option<bool>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const COLUMNS: &str = "id, display_name, last_status_at, listable, max_score, \
    max_score_at, name, requested_review_at, reviewed_at, trendable, usable, \
    created_at, updated_at";

pub const QUALIFIED_COLUMNS: &str = "tags.id, tags.display_name, tags.last_status_at, \
    tags.listable, tags.max_score, tags.max_score_at, tags.name, \
    tags.requested_review_at, tags.reviewed_at, tags.trendable, tags.usable, \
    tags.created_at, tags.updated_at";

#[derive(Debug, Clone, Copy)]
pub struct SearchOptions {
    pub exclude_unlistable: bool,
    pub exclude_unreviewed: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            exclude_unlistable: true,
            exclude_unreviewed: false,
        }
    }
}

impl SearchOptions {
    pub const DEFAULT: Self = Self {
        exclude_unlistable: true,
        exclude_unreviewed: false,
    };
}

impl TagRow {
    fn decision(&self) -> Tag {
        Tag {
            name: self.name.clone(),
            display_name: self.display_name.clone(),
            usable: self.usable,
            listable: self.listable,
            trendable: self.trendable,
            reviewed_at: self.reviewed_at.map(|value| value.and_utc().timestamp()),
            requested_review_at: self
                .requested_review_at
                .map(|value| value.and_utc().timestamp()),
            max_score_at: self.max_score_at.map(|value| value.and_utc().timestamp()),
        }
    }

    pub fn display_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    pub fn formatted_name(&self) -> String {
        format!("#{}", self.display_name())
    }

    pub fn to_param(&self) -> &str {
        &self.name
    }

    pub fn is_usable(&self) -> bool {
        self.decision().is_usable()
    }

    pub fn is_listable(&self) -> bool {
        self.decision().is_listable()
    }

    pub fn is_trendable(&self, trendable_by_default: bool) -> bool {
        self.decision().is_trendable(trendable_by_default)
    }

    pub fn is_decaying(&self, now: i64, max_score_cooldown: i64) -> bool {
        self.decision().is_decaying(now, max_score_cooldown)
    }

    pub fn decision_requires_review(&self) -> bool {
        self.decision().requires_review()
    }

    pub fn history(&self) -> crate::models::trends_history::History {
        crate::models::trends_history::History::new("tags", self.id)
    }

    pub async fn trend(&self, pool: &PgPool) -> AppResult<Option<super::tag_trend::TagTrend>> {
        super::tag_trend::TagTrend::find_by_tag(pool, self.id).await
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tags WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_many(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Self>> {
        Self::find_in_order(pool, ids)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or(AppError::NotFound)
    }

    pub async fn find_by_ids(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Self>> {
        Ok(Self::find_in_order(pool, ids)
            .await?
            .into_iter()
            .flatten()
            .collect())
    }

    async fn find_in_order(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Option<Self>>> {
        crate::models::application_record::find_in_order(
            pool,
            "tags",
            COLUMNS,
            ids,
            |row: &Self| row.id,
        )
        .await
    }

    pub async fn paginated_by_id(
        pool: &PgPool,
        limit: i64,
        cursor: crate::models::paginable::Cursor,
    ) -> AppResult<Vec<Self>> {
        let page = crate::models::paginable::to_a_paginated_by_id(limit, cursor, 1);
        let sql = format!("SELECT {COLUMNS} FROM tags WHERE TRUE{}", page.sql);
        let mut query = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(&*sql));
        for bind in &page.binds {
            query = query.bind(bind);
        }
        let mut rows = query.fetch_all(pool).await?;
        if page.reverse_after_fetch {
            rows.reverse();
        }
        Ok(rows)
    }

    pub async fn update_review(
        &self,
        pool: &PgPool,
        display_name: Option<Option<String>>,
        listable: Option<Option<bool>>,
        trendable: Option<Option<bool>>,
        usable: Option<Option<bool>>,
        reviewed_at: chrono::NaiveDateTime,
    ) -> AppResult<Self> {
        let next_display_name = match &display_name {
            Some(value) => value.clone(),
            None => self.display_name.clone(),
        };

        let decision = Tag {
            name: self.name.clone(),
            display_name: next_display_name.clone(),
            ..self.decision()
        };

        let mut errors = decision.validate();
        if display_name.is_some() && next_display_name != self.display_name {
            if let Some(error) = decision.validate_display_name_change() {
                errors.push(error);
            }
        }
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors.iter().map(|error| error.entry()).collect::<Vec<_>>(),
            ));
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE tags SET display_name = $2, listable = $3, trendable = $4, usable = $5, \
             reviewed_at = $6, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(next_display_name)
        .bind(listable.unwrap_or(self.listable))
        .bind(trendable.unwrap_or(self.trendable))
        .bind(usable.unwrap_or(self.usable))
        .bind(reviewed_at)
        .fetch_one(pool)
        .await?)
    }

    pub async fn reviewed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "reviewed_at IS NOT NULL").await
    }

    pub async fn unreviewed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "reviewed_at IS NULL").await
    }

    pub async fn usable(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "(usable = TRUE OR usable IS NULL)").await
    }

    pub async fn listable(pool: &PgPool) -> AppResult<Vec<Self>> {
        Self::scope(pool, "(listable = TRUE OR listable IS NULL)").await
    }

    pub async fn trendable(pool: &PgPool, trendable_by_default: bool) -> AppResult<Vec<Self>> {
        let predicate = if trendable_by_default {
            "(trendable = TRUE OR trendable IS NULL)"
        } else {
            "trendable = TRUE"
        };
        Self::scope(pool, predicate).await
    }

    async fn scope(pool: &PgPool, predicate: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tags WHERE {predicate}"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn matching_names<S: AsRef<str>>(pool: &PgPool, names: &[S]) -> AppResult<Vec<Self>> {
        let names: Vec<String> = names
            .iter()
            .map(|name| normalize_name(name.as_ref()))
            .collect();
        if names.is_empty() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tags WHERE lower(name) = ANY($1)"
        )))
        .bind(&names)
        .fetch_all(pool)
        .await?)
    }

    pub async fn find_normalized(pool: &PgPool, name: &str) -> AppResult<Option<Self>> {
        let normalized = normalize_name(name);
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tags WHERE lower(name) = lower($1) LIMIT 1"
        )))
        .bind(normalized)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_normalized_or_not_found(pool: &PgPool, name: &str) -> AppResult<Self> {
        Self::find_normalized(pool, name)
            .await?
            .ok_or(AppError::NotFound)
    }

    pub async fn search_for(
        pool: &PgPool,
        term: Option<&str>,
        limit: i64,
        offset: i64,
        options: SearchOptions,
    ) -> AppResult<Vec<Self>> {
        let normalized = normalize_name(term.unwrap_or_default());
        let escaped = crate::models::application_record::sanitize_sql_like(&normalized);

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tags \
             WHERE lower(name) LIKE lower($1) ESCAPE '\\' \
               AND (NOT $4 OR listable = TRUE OR listable IS NULL) \
               AND (NOT $5 OR lower(name) = lower($2) OR reviewed_at IS NOT NULL) \
             ORDER BY length(name) ASC, name ASC \
             LIMIT $3 OFFSET $6"
        )))
        .bind(format!("{escaped}%"))
        .bind(&normalized)
        .bind(limit)
        .bind(options.exclude_unlistable)
        .bind(options.exclude_unreviewed)
        .bind(offset)
        .fetch_all(pool)
        .await?)
    }

    pub async fn recently_used(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {QUALIFIED_COLUMNS} FROM tags \
             INNER JOIN statuses_tags ON statuses_tags.tag_id = tags.id \
             INNER JOIN statuses ON statuses.deleted_at IS NULL \
                                AND statuses.id = statuses_tags.status_id \
             WHERE statuses.id IN (\
                 SELECT id FROM statuses \
                 WHERE deleted_at IS NULL AND account_id = $1 \
                   AND id >= ((date_part('epoch', now() - interval '1 year') * 1000)::bigint << 16) \
                 ORDER BY id DESC LIMIT $2\
             ) \
             GROUP BY tags.id \
             ORDER BY COUNT(*) DESC"
        )))
        .bind(account_id)
        .bind(RECENT_STATUS_LIMIT as i64)
        .fetch_all(pool)
        .await?)
    }

    pub async fn suggestions_for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {QUALIFIED_COLUMNS} FROM tags \
             INNER JOIN statuses_tags ON statuses_tags.tag_id = tags.id \
             INNER JOIN statuses ON statuses.deleted_at IS NULL \
                                AND statuses.id = statuses_tags.status_id \
             WHERE statuses.id IN (\
                 SELECT id FROM statuses \
                 WHERE deleted_at IS NULL AND account_id = $1 \
                   AND id >= ((date_part('epoch', now() - interval '1 year') * 1000)::bigint << 16) \
                 ORDER BY id DESC LIMIT $2\
             ) \
               AND tags.id NOT IN (\
                 SELECT tag_id FROM featured_tags WHERE account_id = $1\
             ) \
             GROUP BY tags.id HAVING COUNT(statuses.id) > 1 \
             ORDER BY COUNT(*) DESC"
        )))
        .bind(account_id)
        .bind(RECENT_STATUS_LIMIT as i64)
        .fetch_all(pool)
        .await?)
    }

    pub async fn find_or_create_by_names_with<S, F>(
        pool: &PgPool,
        names: &[S],
        callback: F,
    ) -> AppResult<Vec<Self>>
    where
        S: AsRef<str>,
        F: FnMut(&Self),
    {
        Ok(
            Self::find_or_create_by_names_with_created(pool, names, callback)
                .await?
                .0,
        )
    }

    async fn find_or_create_by_names_with_created<S, F>(
        pool: &PgPool,
        names: &[S],
        mut callback: F,
    ) -> AppResult<(Vec<Self>, Vec<i64>)>
    where
        S: AsRef<str>,
        F: FnMut(&Self),
    {
        let mut unique = HashSet::new();
        let mut pairs = Vec::new();
        for input in names {
            let display_name = input.as_ref();
            let name = normalize_name(display_name);
            if unique.insert(name.clone()) {
                pairs.push((name, display_name.to_owned()));
            }
        }

        let mut rows = Vec::with_capacity(pairs.len());
        let mut created_ids = Vec::new();
        for (name, display_name) in pairs {
            let row = match Self::find_normalized(pool, &name).await? {
                Some(row) => row,
                None => match Self::create(pool, &name, Some(&display_name)).await {
                    Ok(row) => {
                        created_ids.push(row.id);
                        row
                    }
                    Err(AppError::Db(error)) if crate::error::is_unique_violation(&error) => {
                        Self::find_normalized_or_not_found(pool, &name).await?
                    }
                    // Simply skip invalid hashtags
                    Err(AppError::Validation(_)) => continue,
                    Err(error) => return Err(error),
                },
            };
            callback(&row);
            rows.push(row);
        }
        Ok((rows, created_ids))
    }

    pub async fn find_or_create_by_names<S: AsRef<str>>(
        pool: &PgPool,
        names: &[S],
    ) -> AppResult<Vec<Self>> {
        Self::find_or_create_by_names_with(pool, names, |_| {}).await
    }

    pub async fn find_or_create_by_names_indexed<S: AsRef<str>>(
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        names: &[S],
    ) -> AppResult<Vec<Self>> {
        let (rows, created_ids) =
            Self::find_or_create_by_names_with_created(pool, names, |_| {}).await?;
        crate::support::chewy::strategy::mastodon::update(
            redis,
            crate::config::chewy::enabled_from_process(),
            crate::app::chewy::Index::Tags,
            &created_ids,
        )
        .await?;
        Ok(rows)
    }

    pub async fn create(pool: &PgPool, name: &str, display_name: Option<&str>) -> AppResult<Self> {
        let name = normalize_name(name);
        let display_name = display_name.map(normalize_display_name);
        validate_persisted(&name, display_name.as_deref(), None, false, false)?;

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO tags (name, display_name, created_at, updated_at) \
             VALUES ($1, $2, now(), now()) RETURNING {COLUMNS}"
        )))
        .bind(name)
        .bind(display_name)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update_names(
        &self,
        pool: &PgPool,
        name: Option<&str>,
        display_name: Option<Option<&str>>,
    ) -> AppResult<Self> {
        if name.is_none() && display_name.is_none() {
            return Ok(self.clone());
        }
        let next_name = name
            .map(normalize_name)
            .unwrap_or_else(|| self.name.clone());
        let next_display = match display_name {
            None => self.display_name.clone(),
            Some(None) => None,
            Some(Some(value)) => Some(normalize_display_name(value)),
        };
        let name_changed = name.is_some() && next_name != self.name;
        let display_name_changed = display_name.is_some() && next_display != self.display_name;
        validate_persisted(
            &next_name,
            next_display.as_deref(),
            Some(&self.name),
            name_changed,
            display_name_changed,
        )?;

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE tags SET name = $2, display_name = $3, updated_at = now() \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(next_name)
        .bind(next_display)
        .fetch_one(pool)
        .await?)
    }
}

fn validate_persisted(
    name: &str,
    display_name: Option<&str>,
    previous_name: Option<&str>,
    name_changed: bool,
    display_name_changed: bool,
) -> AppResult<()> {
    let candidate = Tag {
        name: name.to_owned(),
        display_name: display_name.map(str::to_owned),
        ..Tag::default()
    };
    let mut errors = Vec::new();
    // `length: { maximum: HASHTAG_LENGTH_LIMIT }, on: :create`
    if previous_name.is_none() && name.chars().count() > HASHTAG_LENGTH_LIMIT {
        errors.push(Error::NameTooLong.entry());
    }
    for error in candidate.validate() {
        errors.push(error.entry());
    }
    if let Some(old_name) = previous_name {
        if name_changed && candidate.validate_name_change(old_name).is_some() {
            errors.push(Error::NameChanged.entry());
        }
        if display_name_changed && candidate.validate_display_name_change().is_some() {
            errors.push(Error::DisplayNameChanged.entry());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(
            &errors,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_must_contain_a_letter() {
        assert!(matches_name_pattern("ruby"));
        assert!(matches_name_pattern("a"));
        assert!(matches_name_pattern("1a"));
        assert!(!matches_name_pattern("1"));
        assert!(!matches_name_pattern("123"));
    }

    #[test]
    fn underscores_are_both_separator_and_word_character() {
        assert!(!matches_name_pattern("_"));
        assert!(!matches_name_pattern("__"));
        assert!(matches_name_pattern("___"));
    }

    #[test]
    fn separators_are_interior_only() {
        assert!(matches_name_pattern("a·b"));
        assert!(!matches_name_pattern("·ab"));
        assert!(!matches_name_pattern("ab·"));
    }

    #[test]
    fn a_zero_width_non_joiner_may_end_a_name() {
        assert!(matches_name_pattern("a\u{200c}"));
        assert!(matches_name_pattern("\u{200c}a"));
    }

    #[test]
    fn casecmp_is_ascii_only() {
        assert!(casecmp_equal("ruby", "RUBY"));
        assert!(casecmp_equal("Ruby", "ruby"));
        assert!(!casecmp_equal("ruby", "rust"));
        assert!(!casecmp_equal("café", "CAFÉ"));
        assert!(!casecmp_equal("straße", "STRASSE"));
    }

    #[test]
    fn an_empty_display_name_does_not_fall_back() {
        let mut tag = Tag::new("ruby");
        assert_eq!(tag.display_name(), "ruby");
        assert_eq!(tag.formatted_name(), "#ruby");

        tag.display_name = Some(String::new());
        assert_eq!(tag.display_name(), "");
        assert_eq!(tag.formatted_name(), "#");
    }

    #[test]
    fn nil_booleans_take_their_defaults() {
        let tag = Tag::new("ruby");
        assert!(tag.is_usable() && tag.is_listable());
        assert!(!tag.is_trendable(false));
        assert!(tag.is_trendable(true));
    }

    #[test]
    fn decaying_needs_both_bounds() {
        const DAY: i64 = 86_400;
        let now = 1_000_000_000;
        let cooldown = 7 * DAY;

        let with = |at: i64| Tag {
            max_score_at: Some(at),
            ..Tag::new("x")
        };

        assert!(with(now - 3 * DAY).is_decaying(now, cooldown));
        assert!(!with(now - DAY / 2).is_decaying(now, cooldown));
        assert!(!with(now - 8 * DAY).is_decaying(now, cooldown));
        assert!(!Tag::new("x").is_decaying(now, cooldown));
    }
}
