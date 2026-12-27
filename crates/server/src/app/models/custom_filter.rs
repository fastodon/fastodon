use crate::vendor::active_model;
use crate::vendor::ruby_string::is_blank;
use chrono::{Duration, NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};

use crate::error::{AppError, AppResult};
pub use mastodon_core::custom_filter::{Keyword, Match, SearchText};

pub const MODEL_NAME: &str = "custom_filter";
pub const KEYWORD_MODEL_NAME: &str = "custom_filter_keyword";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CustomFilter {
    pub id: i64,
    pub account_id: i64,
    pub phrase: String,
    pub context: Vec<String>,
    pub action: i32,
    pub expires_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl CustomFilter {
    pub fn filter_action(&self) -> Action {
        Action::from_i32(self.action).unwrap_or(Action::Warn)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(pool, "custom_filters", FILTER_COLUMNS, id).await
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM custom_filters WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;

        invalidate_cache(redis, self.account_id).await?;
        Ok(())
    }

    pub async fn update_attributes(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        title: &str,
        context: &[String],
        action: Action,
        expires_at: Option<NaiveDateTime>,
    ) -> AppResult<Self> {
        let mut errors = Vec::new();
        if !is_title_valid(title) {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "title", "blank",
            ));
        }
        if !is_context_valid(context) {
            errors.push(if context.is_empty() {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "context", "blank",
                )
            } else {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "context", "invalid",
                )
            });
        }
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let record = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE custom_filters \
             SET phrase = $2, context = $3, action = $4, expires_at = $5, updated_at = now() \
             WHERE id = $1 RETURNING {FILTER_COLUMNS}"
        )))
        .bind(self.id)
        .bind(title)
        .bind(context)
        .bind(action.as_i32())
        .bind(expires_at)
        .fetch_one(pool)
        .await?;

        invalidate_cache(redis, self.account_id).await?;
        Ok(record)
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct FilterKeyword {
    pub id: i64,
    pub custom_filter_id: i64,
    pub keyword: String,
    pub whole_word: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct FilterStatus {
    pub id: i64,
    pub custom_filter_id: i64,
    pub status_id: i64,
}

#[derive(Debug, Clone)]
pub struct FilterRecord {
    pub filter: CustomFilter,
    pub keywords: Vec<FilterKeyword>,
    pub statuses: Vec<FilterStatus>,
}

pub const FILTER_COLUMNS: &str =
    "id, account_id, phrase, context, action, expires_at, created_at, updated_at";

impl FilterRecord {
    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<FilterRecord>> {
        let filters = sqlx::query_as::<_, CustomFilter>(sqlx::AssertSqlSafe(format!(
            "SELECT {FILTER_COLUMNS} FROM custom_filters WHERE account_id = $1 ORDER BY id ASC"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?;

        let ids: Vec<i64> = filters.iter().map(|filter| filter.id).collect();

        let all_keywords = sqlx::query_as::<_, FilterKeyword>(
            "SELECT id, custom_filter_id, keyword, whole_word FROM custom_filter_keywords \
             WHERE custom_filter_id = ANY($1) ORDER BY id ASC",
        )
        .bind(&ids)
        .fetch_all(pool)
        .await?;

        let all_statuses = sqlx::query_as::<_, FilterStatus>(
            "SELECT id, custom_filter_id, status_id FROM custom_filter_statuses \
             WHERE custom_filter_id = ANY($1) ORDER BY id ASC",
        )
        .bind(&ids)
        .fetch_all(pool)
        .await?;

        Ok(filters
            .into_iter()
            .map(|filter| {
                let keywords = all_keywords
                    .iter()
                    .filter(|row| row.custom_filter_id == filter.id)
                    .cloned()
                    .collect();
                let statuses = all_statuses
                    .iter()
                    .filter(|row| row.custom_filter_id == filter.id)
                    .cloned()
                    .collect();
                FilterRecord {
                    filter,
                    keywords,
                    statuses,
                }
            })
            .collect())
    }

    pub async fn find_for_account(
        pool: &PgPool,
        account_id: i64,
        id: i64,
    ) -> AppResult<FilterRecord> {
        let filter = sqlx::query_as::<_, CustomFilter>(sqlx::AssertSqlSafe(format!(
            "SELECT {FILTER_COLUMNS} FROM custom_filters WHERE id = $1 AND account_id = $2"
        )))
        .bind(id)
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)?;

        let keywords = FilterKeyword::for_filter(pool, filter.id).await?;
        let statuses = fetch_statuses(pool, filter.id).await?;

        Ok(FilterRecord {
            filter,
            keywords,
            statuses,
        })
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        body: &Value,
    ) -> AppResult<FilterRecord> {
        let attrs = FilterAttrs::from_json(body);

        let title = attrs.title.clone().unwrap_or_default();
        let context = attrs
            .context
            .clone()
            .map(|raw| normalize_context(&raw))
            .unwrap_or_default();
        let action = attrs
            .filter_action
            .as_deref()
            .and_then(Action::from_name)
            .unwrap_or(Action::Warn);
        let expires_at = resolve_expires_at(attrs.expires_in, None);

        let keyword_plans = resolve_keyword_plans(&[], attrs.keywords.as_deref().unwrap_or(&[]))?;

        let errors = validate(
            &keyword_plans,
            attrs.filter_action.as_deref(),
            &title,
            &context,
        );
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let mut tx: Transaction<'_, Postgres> = pool.begin().await?;

        let filter = sqlx::query_as::<_, CustomFilter>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO custom_filters (account_id, phrase, context, action, expires_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, now(), now()) \
             RETURNING {FILTER_COLUMNS}"
        )))
        .bind(account_id)
        .bind(&title)
        .bind(&context)
        .bind(action.as_i32())
        .bind(expires_at)
        .fetch_one(&mut *tx)
        .await?;

        let keywords = apply_keyword_plans(&mut tx, filter.id, keyword_plans).await?;

        tx.commit().await?;

        invalidate_cache(redis, account_id).await?;

        Ok(FilterRecord {
            filter,
            keywords,
            statuses: Vec::new(),
        })
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        body: &Value,
    ) -> AppResult<FilterRecord> {
        let attrs = FilterAttrs::from_json(body);

        let title = attrs
            .title
            .clone()
            .unwrap_or_else(|| self.filter.phrase.clone());
        let context = attrs
            .context
            .clone()
            .map(|raw| normalize_context(&raw))
            .unwrap_or_else(|| self.filter.context.clone());
        let action = match attrs.filter_action.as_deref() {
            None => self.filter.filter_action(),
            Some(name) => Action::from_name(name).unwrap_or(self.filter.filter_action()),
        };
        let expires_at = resolve_expires_at(attrs.expires_in, self.filter.expires_at);

        let keyword_plans =
            resolve_keyword_plans(&self.keywords, attrs.keywords.as_deref().unwrap_or(&[]))?;

        let errors = validate(
            &keyword_plans,
            attrs.filter_action.as_deref(),
            &title,
            &context,
        );
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let mut tx: Transaction<'_, Postgres> = pool.begin().await?;

        let filter = sqlx::query_as::<_, CustomFilter>(sqlx::AssertSqlSafe(format!(
            "UPDATE custom_filters SET phrase = $2, context = $3, action = $4, expires_at = $5, updated_at = now() \
             WHERE id = $1 \
             RETURNING {FILTER_COLUMNS}"
        )))
        .bind(self.filter.id)
        .bind(&title)
        .bind(&context)
        .bind(action.as_i32())
        .bind(expires_at)
        .fetch_one(&mut *tx)
        .await?;

        let keywords = apply_keyword_plans(&mut tx, filter.id, keyword_plans).await?;

        tx.commit().await?;

        invalidate_cache(redis, self.filter.account_id).await?;

        Ok(FilterRecord {
            filter,
            keywords,
            statuses: self.statuses.clone(),
        })
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        self.filter.destroy(pool, redis).await
    }
}

async fn fetch_statuses(pool: &PgPool, filter_id: i64) -> AppResult<Vec<FilterStatus>> {
    let rows = sqlx::query_as::<_, FilterStatus>(
        "SELECT id, custom_filter_id, status_id FROM custom_filter_statuses \
         WHERE custom_filter_id = $1 ORDER BY id ASC",
    )
    .bind(filter_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

fn resolve_expires_at(
    expires_in: Option<Option<i64>>,
    current: Option<NaiveDateTime>,
) -> Option<NaiveDateTime> {
    match expires_in {
        None => current,
        Some(None) => None,
        Some(Some(seconds)) => Some(Utc::now().naive_utc() + Duration::seconds(seconds)),
    }
}

struct FilterAttrs {
    title: Option<String>,
    context: Option<Vec<String>>,
    filter_action: Option<String>,
    expires_in: Option<Option<i64>>,
    keywords: Option<Vec<KeywordAttrs>>,
}

impl FilterAttrs {
    fn from_json(body: &Value) -> Self {
        let obj = body.as_object();
        let get = |key: &str| obj.and_then(|map| map.get(key));

        let title = get("title").map(crate::vendor::json_ld::context::json_to_string);
        let filter_action =
            get("filter_action").map(crate::vendor::json_ld::context::json_to_string);

        let context = match get("context") {
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .map(crate::vendor::json_ld::context::json_to_string)
                    .collect(),
            ),
            _ => None,
        };

        let expires_in = get("expires_in").map(|value| match value {
            Value::Null => None,
            Value::String(text) if text.trim().is_empty() => None,
            Value::String(text) => Some(crate::vendor::ruby_coerce::to_i(text)),
            Value::Number(number) => Some(
                number
                    .as_i64()
                    .unwrap_or_else(|| number.as_f64().unwrap_or(0.0) as i64),
            ),
            _ => None,
        });

        let keywords = match get("keywords_attributes") {
            Some(Value::Array(items)) => Some(items.iter().map(KeywordAttrs::from_json).collect()),
            _ => None,
        };

        FilterAttrs {
            title,
            context,
            filter_action,
            expires_in,
            keywords,
        }
    }
}

#[derive(Debug, Clone)]
struct KeywordAttrs {
    id: Option<String>,
    keyword: Option<String>,
    keyword_blank: bool,
    whole_word: Option<bool>,
    whole_word_blank: bool,
    destroy: bool,
}

impl KeywordAttrs {
    fn from_json(value: &Value) -> Self {
        let obj = value.as_object();
        let get = |key: &str| obj.and_then(|map| map.get(key));

        let id = match get("id") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if text.trim().is_empty() => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Number(number)) => Some(number.to_string()),
            Some(_) => None,
        };

        let keyword_field = get("keyword");
        let keyword_blank = keyword_field.map(json_blank).unwrap_or(true);
        let keyword = keyword_field.map(crate::vendor::json_ld::context::json_to_string);

        let whole_word_field = get("whole_word");
        let whole_word_blank = whole_word_field.map(json_blank).unwrap_or(true);
        let whole_word = whole_word_field.map(active_model::truthy_json);

        let destroy = get("_destroy")
            .map(active_model::truthy_json)
            .unwrap_or(false);

        KeywordAttrs {
            id,
            keyword,
            keyword_blank,
            whole_word,
            whole_word_blank,
            destroy,
        }
    }
}

fn json_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !*flag,
        Value::String(text) => is_blank(text),
        Value::Number(_) => false,
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
    }
}

enum KeywordPlan {
    Insert {
        keyword: String,
        whole_word: bool,
    },
    Update {
        id: i64,
        keyword: String,
        whole_word: bool,
    },
    Destroy {
        id: i64,
    },
}

fn resolve_keyword_plans(
    existing: &[FilterKeyword],
    attrs: &[KeywordAttrs],
) -> AppResult<Vec<KeywordPlan>> {
    let mut plans = Vec::with_capacity(attrs.len());

    for attr in attrs {
        match &attr.id {
            Some(id) => {
                let row = existing
                    .iter()
                    .find(|row| &row.id.to_string() == id)
                    .ok_or(AppError::NotFound)?;

                if attr.destroy {
                    plans.push(KeywordPlan::Destroy { id: row.id });
                } else {
                    let keyword = attr.keyword.clone().unwrap_or_else(|| row.keyword.clone());
                    let whole_word = attr.whole_word.unwrap_or(row.whole_word);
                    plans.push(KeywordPlan::Update {
                        id: row.id,
                        keyword,
                        whole_word,
                    });
                }
            }
            None => {
                if attr.destroy {
                    continue;
                }
                if attr.keyword_blank && attr.whole_word_blank {
                    continue;
                }
                let keyword = attr.keyword.clone().unwrap_or_default();
                let whole_word = attr.whole_word.unwrap_or(true);
                plans.push(KeywordPlan::Insert {
                    keyword,
                    whole_word,
                });
            }
        }
    }

    Ok(plans)
}

async fn apply_keyword_plans(
    tx: &mut Transaction<'_, Postgres>,
    filter_id: i64,
    plans: Vec<KeywordPlan>,
) -> AppResult<Vec<FilterKeyword>> {
    for plan in plans {
        match plan {
            KeywordPlan::Insert {
                keyword,
                whole_word,
            } => {
                sqlx::query(
                    "INSERT INTO custom_filter_keywords \
                     (custom_filter_id, keyword, whole_word, created_at, updated_at) \
                     VALUES ($1, $2, $3, now(), now())",
                )
                .bind(filter_id)
                .bind(keyword)
                .bind(whole_word)
                .execute(&mut **tx)
                .await?;
            }
            KeywordPlan::Update {
                id,
                keyword,
                whole_word,
            } => {
                sqlx::query(
                    "UPDATE custom_filter_keywords SET keyword = $2, whole_word = $3, updated_at = now() \
                     WHERE id = $1",
                )
                .bind(id)
                .bind(keyword)
                .bind(whole_word)
                .execute(&mut **tx)
                .await?;
            }
            KeywordPlan::Destroy { id } => {
                sqlx::query("DELETE FROM custom_filter_keywords WHERE id = $1")
                    .bind(id)
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }

    let keywords = sqlx::query_as::<_, FilterKeyword>(
        "SELECT id, custom_filter_id, keyword, whole_word FROM custom_filter_keywords \
         WHERE custom_filter_id = $1 ORDER BY id ASC",
    )
    .bind(filter_id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(keywords)
}

fn validate(
    keyword_plans: &[KeywordPlan],
    action_name_given: Option<&str>,
    title: &str,
    context: &[String],
) -> Vec<crate::app::lib::validation_error_formatter::Entry> {
    let mut messages = Vec::new();

    if let Some(name) = action_name_given {
        if Action::from_name(name).is_none() {
            messages.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "action",
                "inclusion",
            ));
        }
    }

    for plan in keyword_plans {
        let keyword = match plan {
            KeywordPlan::Insert { keyword, .. } | KeywordPlan::Update { keyword, .. } => keyword,
            KeywordPlan::Destroy { .. } => continue,
        };

        if is_blank(keyword) {
            messages.push(keyword_entry("blank"));
        }
        if keyword.chars().count() > KEYWORD_LENGTH_LIMIT {
            messages.push(keyword_entry("too_long").counting(KEYWORD_LENGTH_LIMIT as i64));
        }
    }

    if is_blank(title) {
        messages.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME, "title", "blank",
        ));
    }
    if context.is_empty() {
        messages.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME, "context", "blank",
        ));
    }
    if title.chars().count() > TITLE_LENGTH_LIMIT {
        messages.push(
            crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "title", "too_long",
            )
            .counting(TITLE_LENGTH_LIMIT as i64),
        );
    }
    if !is_context_valid(context) {
        messages.push(crate::app::lib::validation_error_formatter::Entry::key(
            MODEL_NAME,
            "context",
            "filters.errors.invalid_context",
        ));
    }

    messages
}

fn keyword_entry(kind: &str) -> crate::app::lib::validation_error_formatter::Entry {
    crate::app::lib::validation_error_formatter::Entry::new(KEYWORD_MODEL_NAME, "keyword", kind)
        .nested(MODEL_NAME, "keywords")
}

pub(crate) async fn invalidate_cache(
    redis: &mut ConnectionManager,
    account_id: i64,
) -> AppResult<()> {
    crate::config::cache::delete(redis, &filters_cache_key(account_id)).await?;
    let payload = serde_json::json!({ "event": "filters_changed" }).to_string();

    for channel in [
        format!("timeline:{account_id}"),
        format!("timeline:system:{account_id}"),
    ] {
        let _: () = redis::cmd("PUBLISH")
            .arg(channel)
            .arg(&payload)
            .query_async(redis)
            .await?;
    }

    Ok(())
}

#[cfg(test)]
mod record_tests {
    use super::*;

    #[test]
    fn json_blank_matches_rails_blank_semantics() {
        assert!(json_blank(&Value::Null));
        assert!(json_blank(&Value::Bool(false)));
        assert!(!json_blank(&Value::Bool(true)));
        assert!(json_blank(&Value::String(String::new())));
        assert!(json_blank(&Value::String("   ".into())));
        assert!(!json_blank(&Value::String("x".into())));
        assert!(!json_blank(&Value::Number(0.into())));
    }

    #[test]
    fn resolve_expires_at_is_tri_state() {
        let now = Utc::now().naive_utc();
        assert_eq!(resolve_expires_at(None, Some(now)), Some(now));
        assert_eq!(resolve_expires_at(Some(None), Some(now)), None);
        assert!(resolve_expires_at(Some(Some(0)), None).is_some());
    }

    #[test]
    fn keyword_plans_skip_all_blank_new_entries_but_not_destroy_flagged_existing_ones() {
        let existing = vec![FilterKeyword {
            id: 1,
            custom_filter_id: 10,
            keyword: "old".into(),
            whole_word: true,
        }];

        let blank_new = KeywordAttrs {
            id: None,
            keyword: None,
            keyword_blank: true,
            whole_word: None,
            whole_word_blank: true,
            destroy: false,
        };
        let plans = resolve_keyword_plans(&existing, &[blank_new]).unwrap();
        assert_eq!(plans.len(), 0);

        let destroy_existing = KeywordAttrs {
            id: Some("1".into()),
            keyword: None,
            keyword_blank: true,
            whole_word: None,
            whole_word_blank: true,
            destroy: true,
        };
        let plans = resolve_keyword_plans(&existing, &[destroy_existing]).unwrap();
        assert!(matches!(plans[0], KeywordPlan::Destroy { id: 1 }));

        let unknown = KeywordAttrs {
            id: Some("999".into()),
            keyword: Some("x".into()),
            keyword_blank: false,
            whole_word: None,
            whole_word_blank: true,
            destroy: false,
        };
        assert!(matches!(
            resolve_keyword_plans(&existing, &[unknown]),
            Err(AppError::NotFound)
        ));
    }

    #[test]
    fn validate_orders_keyword_errors_before_action_and_title() {
        let plans = vec![KeywordPlan::Insert {
            keyword: "   ".into(),
            whole_word: true,
        }];
        let messages: Vec<String> = validate(&plans, Some("nope"), "", &[])
            .iter()
            .map(|entry| entry.full_message("en"))
            .collect();
        assert_eq!(
            messages,
            vec![
                "Action is not included in the list",
                "Keywords keyword can't be blank",
                "Title can't be blank",
                "Context can't be blank",
                "Context None or invalid context supplied",
            ]
        );
    }
}

pub const TITLE_LENGTH_LIMIT: usize = 256;
pub const KEYWORD_LENGTH_LIMIT: usize = 512;

pub const VALID_CONTEXTS: [&str; 5] = ["home", "notifications", "public", "thread", "account"];

pub const EXPIRATION_DURATIONS: [i64; 6] = [
    30 * 60,
    60 * 60,
    6 * 60 * 60,
    12 * 60 * 60,
    24 * 60 * 60,
    7 * 24 * 60 * 60,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Warn,
    Hide,
    Blur,
}

impl Action {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Warn => 0,
            Self::Hide => 1,
            Self::Blur => 2,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Warn),
            1 => Some(Self::Hide),
            2 => Some(Self::Blur),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Hide => "hide",
            Self::Blur => "blur",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "warn" => Some(Self::Warn),
            "hide" => Some(Self::Hide),
            "blur" => Some(Self::Blur),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedFilter {
    pub id: i64,
    pub title: String,
    pub action: Action,
    pub context: Vec<String>,
    pub expires_at: Option<i64>,
    pub keywords: Vec<Keyword>,
    pub status_ids: Vec<i64>,
}

impl CachedFilter {
    pub fn is_expired(&self, now: i64) -> bool {
        self.expires_at.is_some_and(|at| at < now)
    }

    pub fn expires_in(&self, now: i64) -> Option<i64> {
        let expires_at = self.expires_at?;

        EXPIRATION_DURATIONS
            .into_iter()
            .find(|duration| now + duration >= expires_at)
    }
}

/// One filter as `cached_filters_for` keeps it in the cache: its keywords as text, made into
/// matchers on each read.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredFilter {
    id: i64,
    title: String,
    action: i32,
    context: Vec<String>,
    expires_at: Option<i64>,
    keywords: Vec<(String, bool)>,
    status_ids: Vec<i64>,
}

/// `Rails.cache`'s default `expires_in`.
const FILTERS_CACHE_EXPIRES_IN: i64 = 10 * 60;

fn filters_cache_key(account_id: i64) -> String {
    format!("filters:v3:{account_id}")
}

/// `CustomFilter.cached_filters_for`: the account's active filters, read through
/// `filters:v3:{account_id}`, then the expired ones left out.
pub async fn cached_filters_for(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    now: i64,
) -> AppResult<Vec<CachedFilter>> {
    let stored = crate::config::cache::fetch_with_expiry(
        redis,
        &filters_cache_key(account_id),
        FILTERS_CACHE_EXPIRES_IN,
        || async {
            Ok(serde_json::to_value(
                stored_filters(pool, account_id, now).await?,
            )?)
        },
    )
    .await?;
    let stored: Vec<StoredFilter> = serde_json::from_value(stored).unwrap_or_default();
    let mut filters: Vec<CachedFilter> = stored
        .into_iter()
        .map(|filter| CachedFilter {
            id: filter.id,
            title: filter.title,
            action: Action::from_i32(filter.action).unwrap_or(Action::Warn),
            context: filter.context,
            expires_at: filter.expires_at,
            keywords: filter
                .keywords
                .into_iter()
                .map(|(keyword, whole_word)| Keyword::new(keyword, whole_word))
                .collect(),
            status_ids: filter.status_ids,
        })
        .collect();
    filters.retain(|filter| !filter.is_expired(now));
    Ok(filters)
}

async fn stored_filters(pool: &PgPool, account_id: i64, now: i64) -> AppResult<Vec<StoredFilter>> {
    #[derive(sqlx::FromRow)]
    struct FilterRow {
        filter_id: i64,
        phrase: String,
        action: i32,
        context: Vec<String>,
        expires_at: Option<NaiveDateTime>,
        keyword: Option<String>,
        whole_word: Option<bool>,
        status_id: Option<i64>,
    }

    let now_time = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or(chrono::DateTime::UNIX_EPOCH)
        .naive_utc();
    let rows = sqlx::query_as::<_, FilterRow>(
        "SELECT f.id AS filter_id, f.phrase, f.action, f.context, f.expires_at, \
                k.keyword, k.whole_word, NULL::bigint AS status_id \
         FROM custom_filter_keywords k \
         LEFT OUTER JOIN custom_filters f ON f.id = k.custom_filter_id \
         WHERE f.account_id = $1 AND (f.expires_at IS NULL OR f.expires_at > $2) \
         UNION ALL \
         SELECT f.id, f.phrase, f.action, f.context, f.expires_at, NULL, NULL, s.status_id \
         FROM custom_filter_statuses s \
         LEFT OUTER JOIN custom_filters f ON f.id = s.custom_filter_id \
         WHERE f.account_id = $1 AND (f.expires_at IS NULL OR f.expires_at > $2)",
    )
    .bind(account_id)
    .bind(now_time)
    .fetch_all(pool)
    .await?;

    let mut filters: Vec<StoredFilter> = Vec::new();
    for row in rows {
        let index = match filters.iter().position(|filter| filter.id == row.filter_id) {
            Some(index) => index,
            None => {
                filters.push(StoredFilter {
                    id: row.filter_id,
                    title: row.phrase,
                    action: row.action,
                    context: row.context,
                    expires_at: row
                        .expires_at
                        .map(|expires_at| expires_at.and_utc().timestamp()),
                    keywords: Vec::new(),
                    status_ids: Vec::new(),
                });
                filters.len() - 1
            }
        };
        if let Some(keyword) = row.keyword {
            filters[index]
                .keywords
                .push((keyword, row.whole_word.unwrap_or(false)));
        }
        if let Some(status_id) = row.status_id {
            filters[index].status_ids.push(status_id);
        }
    }
    Ok(filters)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterResult {
    pub filter_id: i64,
    pub keyword_matches: Vec<String>,
    pub status_matches: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub id: i64,
    pub reblog_of_id: Option<i64>,
    pub searchable_text: String,
}

pub fn apply_cached_filters(filters: &[CachedFilter], status: &Status) -> Vec<FilterResult> {
    let searchable_text = SearchText::new(&status.searchable_text);

    filters
        .iter()
        .filter_map(|filter| {
            let keyword_match = filter
                .keywords
                .iter()
                .filter_map(|keyword| keyword.find_range_in(&searchable_text))
                .min_by_key(|(start, _)| *start)
                .map(|(start, end)| searchable_text.text_in_range(start, end));

            let mut status_matches: Vec<i64> = Vec::new();

            if !filter.status_ids.is_empty() {
                for candidate in [Some(status.id), status.reblog_of_id].into_iter().flatten() {
                    if filter.status_ids.contains(&candidate)
                        && !status_matches.contains(&candidate)
                    {
                        status_matches.push(candidate);
                    }
                }
            }

            let keyword_matches: Vec<String> = keyword_match.into_iter().collect();

            let keywords_blank = keyword_matches.iter().all(|text| text.is_empty());

            if keywords_blank && status_matches.is_empty() {
                return None;
            }

            Some(FilterResult {
                filter_id: filter.id,
                keyword_matches,
                status_matches,
            })
        })
        .collect()
}

pub fn normalize_context<S: AsRef<str>>(context: &[S]) -> Vec<String> {
    context
        .iter()
        .filter_map(|entry| {
            let stripped = crate::vendor::ruby_string::strip(entry.as_ref());

            if is_blank(stripped) {
                None
            } else {
                Some(stripped.to_owned())
            }
        })
        .collect()
}

pub fn is_context_valid<S: AsRef<str>>(normalized: &[S]) -> bool {
    !normalized.is_empty()
        && normalized
            .iter()
            .all(|entry| VALID_CONTEXTS.contains(&entry.as_ref()))
}

pub fn irreversible_to_action(value: Option<&str>) -> Action {
    if crate::vendor::active_model::truthy(value) {
        Action::Hide
    } else {
        Action::Warn
    }
}

pub fn is_title_valid(title: &str) -> bool {
    !is_blank(title) && title.chars().count() <= TITLE_LENGTH_LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;
    use mastodon_core::case_folding::case_fold;

    fn find(keyword: &str, whole_word: bool, text: &str) -> Option<String> {
        Keyword::new(keyword, whole_word)
            .find(text)
            .map(|found| found.text)
    }

    #[test]
    fn a_plain_keyword_matches_case_insensitively() {
        assert_eq!(find("cat", false, "a CAT here"), Some("CAT".into()));
        assert_eq!(find("CAT", false, "a cat here"), Some("cat".into()));
        assert_eq!(find("cat", false, "concatenate"), Some("cat".into()));
    }

    #[test]
    fn whole_word_anchors_both_ends() {
        assert_eq!(find("cat", true, "a cat here"), Some("cat".into()));
        assert_eq!(find("cat", true, "concatenate"), None);
        assert_eq!(find("cat", true, "cats"), None);
    }

    #[test]
    fn boundaries_follow_the_keywords_own_edges() {
        assert_eq!(find(".foo", true, "a.foo"), Some(".foo".into()));
        assert_eq!(find("foo.", true, "foo.bar"), Some("foo.".into()));
        assert_eq!(find("-", true, "a-b"), Some("-".into()));
    }

    #[test]
    fn boundaries_are_unicode_aware() {
        assert_eq!(find("кот", true, "кот дома"), Some("кот".into()));
        assert_eq!(find("кот", true, "котёнок"), None);
        assert_eq!(find("日本", true, "日本 です"), Some("日本".into()));
        assert_eq!(find("日本", true, "日本語"), None);
        assert_eq!(find("café", true, "a café here"), Some("café".into()));
        assert_eq!(find("café", true, "cafés"), None);
    }

    #[test]
    fn full_case_folding_matches_across_expansions() {
        assert_eq!(find("ss", false, "straße"), Some("ß".into()));
        assert_eq!(find("ß", false, "strasse"), Some("ss".into()));
        assert_eq!(find("ß", false, "STRASSE"), Some("SS".into()));
        assert_eq!(find("ffi", false, "ﬃ"), Some("ﬃ".into()));
        assert_eq!(find("ﬁ", false, "file"), Some("fi".into()));
    }

    #[test]
    fn a_match_cannot_end_mid_character() {
        assert_eq!(find("s", false, "ß"), None);
        assert_eq!(find("sß", false, "ßs"), None);

        assert!(case_fold("ß").contains(&case_fold("s")));
        assert!(case_fold("ßs").contains(&case_fold("sß")));
    }

    #[test]
    fn context_is_normalized_then_validated() {
        assert_eq!(normalize_context(&["  home  "]), ["home"]);
        assert_eq!(normalize_context(&["home", ""]), ["home"]);
        assert!(normalize_context(&[""]).is_empty());

        assert!(is_context_valid(&["home"]));
        assert!(is_context_valid(&["home", "home"]));
        assert!(!is_context_valid(&["HOME"]));
        assert!(!is_context_valid::<&str>(&[]));
    }

    #[test]
    fn an_nbsp_is_not_stripped_but_an_nbsp_only_entry_is_dropped() {
        assert_eq!(normalize_context(&["\u{a0}home"]), ["\u{a0}home"]);
        assert!(!is_context_valid(&normalize_context(&["\u{a0}home"])));

        assert!(normalize_context(&["\u{a0}"]).is_empty());
        assert_eq!(normalize_context(&["home", "\u{a0}"]), ["home"]);
    }

    #[test]
    fn irreversible_follows_activemodels_boolean_cast() {
        for value in ["", "0", "f", "F", "false", "FALSE", "off", "OFF"] {
            assert_eq!(
                irreversible_to_action(Some(value)),
                Action::Warn,
                "{value:?}"
            );
        }
        for value in ["1", "true", "t", "no", "False", "Off", " ", "yes"] {
            assert_eq!(
                irreversible_to_action(Some(value)),
                Action::Hide,
                "{value:?}"
            );
        }
        assert_eq!(irreversible_to_action(None), Action::Warn);
    }

    #[test]
    fn nested_json_booleans_distinguish_integer_and_float_zero() {
        assert!(!active_model::truthy_json(&serde_json::json!(0)));
        assert!(active_model::truthy_json(&serde_json::json!(0.0)));
    }

    #[test]
    fn action_names_and_integers_round_trip() {
        for action in [Action::Warn, Action::Hide, Action::Blur] {
            assert_eq!(Action::from_name(action.name()), Some(action));
            assert_eq!(Action::from_i32(action.as_i32()), Some(action));
        }
    }
}

impl FilterKeyword {
    pub async fn find_for_account(pool: &PgPool, account_id: i64, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(
            "SELECT custom_filter_keywords.id, custom_filter_keywords.custom_filter_id, \
                    custom_filter_keywords.keyword, custom_filter_keywords.whole_word \
             FROM custom_filter_keywords \
             JOIN custom_filters ON custom_filters.id = custom_filter_keywords.custom_filter_id \
             WHERE custom_filter_keywords.id = $1 AND custom_filters.account_id = $2",
        )
        .bind(id)
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(crate::error::AppError::NotFound)
    }

    pub async fn for_filter(pool: &PgPool, filter_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(
            "SELECT id, custom_filter_id, keyword, whole_word FROM custom_filter_keywords \
             WHERE custom_filter_id = $1 ORDER BY id ASC",
        )
        .bind(filter_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        filter_id: i64,
        keyword: &str,
        whole_word: bool,
    ) -> AppResult<Self> {
        if is_blank(keyword) {
            return Err(crate::app::lib::validation_error_formatter::error(
                KEYWORD_MODEL_NAME,
                "keyword",
                "blank",
            ));
        }

        let record = sqlx::query_as::<_, Self>(
            "INSERT INTO custom_filter_keywords \
             (custom_filter_id, keyword, whole_word, created_at, updated_at) \
             VALUES ($1, $2, $3, now(), now()) \
             RETURNING id, custom_filter_id, keyword, whole_word",
        )
        .bind(filter_id)
        .bind(keyword)
        .bind(whole_word)
        .fetch_one(pool)
        .await?;

        invalidate_cache(redis, account_id).await?;
        Ok(record)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        keyword: Option<&str>,
        whole_word: Option<bool>,
    ) -> AppResult<Self> {
        let keyword = keyword.unwrap_or(&self.keyword);
        if is_blank(keyword) {
            return Err(crate::app::lib::validation_error_formatter::error(
                KEYWORD_MODEL_NAME,
                "keyword",
                "blank",
            ));
        }

        let record = sqlx::query_as::<_, Self>(
            "UPDATE custom_filter_keywords \
             SET keyword = $2, whole_word = $3, updated_at = now() \
             WHERE id = $1 RETURNING id, custom_filter_id, keyword, whole_word",
        )
        .bind(self.id)
        .bind(keyword)
        .bind(whole_word.unwrap_or(self.whole_word))
        .fetch_one(pool)
        .await?;

        invalidate_cache(redis, account_id).await?;
        Ok(record)
    }

    pub async fn destroy(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
    ) -> AppResult<()> {
        sqlx::query("DELETE FROM custom_filter_keywords WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        invalidate_cache(redis, account_id).await?;
        Ok(())
    }
}
