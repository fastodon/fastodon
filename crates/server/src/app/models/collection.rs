use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const MAX_ITEMS: i64 = 25;
pub const NAME_LENGTH_HARD_LIMIT: usize = 256;
pub const DESCRIPTION_LENGTH_HARD_LIMIT: usize = 2048;
pub const LOCAL_NAME_LIMIT: usize = 40;
pub const LOCAL_DESCRIPTION_LIMIT: usize = 100;

pub const COLUMNS: &str = "id, account_id, created_at, description, description_html, \
                           discoverable, item_count, language, local, name, \
                           original_number_of_items, sensitive, tag_id, updated_at, uri, url";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Collection {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub description: Option<String>,
    pub description_html: Option<String>,
    pub discoverable: bool,
    pub item_count: i32,
    pub language: Option<String>,
    pub local: bool,
    pub name: String,
    pub original_number_of_items: Option<i32>,
    pub sensitive: bool,
    pub tag_id: Option<i64>,
    pub updated_at: NaiveDateTime,
    pub uri: Option<String>,
    pub url: Option<String>,
}

pub const MODEL_NAME: &str = "collection";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    NameTooLong(usize),
    DescriptionTooLong(usize),
    DescriptionHtmlTooLong(usize),
    LocalNotIncluded,
    SensitiveNotIncluded,
    DiscoverableNotIncluded,
    UriBlank,
    OriginalNumberOfItemsBlank,
    OriginalNumberOfItemsNotANumber,
    OriginalNumberOfItemsTooSmall,
    LanguageInvalid,
    TagUnusable,
    TooManyItems(i64),
    TooManyCollections(i64),
}

impl Error {
    pub fn attribute(&self) -> &'static str {
        match self {
            Self::NameBlank | Self::NameTooLong(_) => "name",
            Self::DescriptionTooLong(_) => "description",
            Self::DescriptionHtmlTooLong(_) => "description_html",
            Self::LocalNotIncluded => "local",
            Self::SensitiveNotIncluded => "sensitive",
            Self::DiscoverableNotIncluded => "discoverable",
            Self::UriBlank => "uri",
            Self::OriginalNumberOfItemsBlank
            | Self::OriginalNumberOfItemsNotANumber
            | Self::OriginalNumberOfItemsTooSmall => "original_number_of_items",
            Self::LanguageInvalid => "language",
            Self::TagUnusable => "tag_name",
            Self::TooManyItems(_) => "collection_items",
            Self::TooManyCollections(_) => "base",
        }
    }

    pub fn error_type(&self) -> &'static str {
        match self {
            Self::NameBlank | Self::UriBlank | Self::OriginalNumberOfItemsBlank => "blank",
            Self::NameTooLong(_)
            | Self::DescriptionTooLong(_)
            | Self::DescriptionHtmlTooLong(_) => "too_long",
            Self::LocalNotIncluded | Self::SensitiveNotIncluded | Self::DiscoverableNotIncluded => {
                "inclusion"
            }
            Self::OriginalNumberOfItemsNotANumber => "not_a_number",
            Self::OriginalNumberOfItemsTooSmall => "greater_than_or_equal_to",
            Self::LanguageInvalid => "invalid",
            Self::TagUnusable => "unusable",
            Self::TooManyItems(_) | Self::TooManyCollections(_) => "too_many",
        }
    }

    pub fn entry(&self) -> crate::app::lib::validation_error_formatter::Entry {
        use crate::app::lib::validation_error_formatter::Entry;

        let entry = Entry::new(MODEL_NAME, self.attribute(), self.error_type());
        match self {
            Self::NameTooLong(limit)
            | Self::DescriptionTooLong(limit)
            | Self::DescriptionHtmlTooLong(limit) => entry.counting(*limit as i64),
            Self::OriginalNumberOfItemsTooSmall => entry.with("count", "0"),
            Self::TagUnusable => Entry::new(MODEL_NAME, "tag", "unusable").reported_as("tag_name"),
            Self::TooManyItems(count) => entry.counting(*count),
            Self::TooManyCollections(count) => {
                Entry::new(MODEL_NAME, "collection_items", "too_many")
                    .counting(*count)
                    .reported_as("base")
            }
            _ => entry,
        }
    }

    pub fn message(&self, locale: &str) -> String {
        self.entry().full_message(locale)
    }
}

pub fn record_invalid(errors: &[Error]) -> AppError {
    let entries: Vec<_> = errors.iter().map(Error::entry).collect();
    AppError::RecordInvalid(
        crate::app::lib::validation_error_formatter::ValidationError::record_invalid(
            MODEL_NAME, &entries,
        ),
    )
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionAttributes {
    pub account_id: Option<i64>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub description_html: Option<String>,
    pub local: Option<bool>,
    pub sensitive: Option<bool>,
    pub discoverable: Option<bool>,
    pub uri: Option<String>,
    pub original_number_of_items: Option<i32>,
    pub language: Option<String>,
    pub tag_id: Option<i64>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionChanges {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub language: Option<Option<String>>,
    pub sensitive: Option<bool>,
    pub discoverable: Option<bool>,
    pub tag_id: Option<Option<i64>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SavedChanges {
    pub name: bool,
    pub description: bool,
    pub description_html: bool,
    pub language: bool,
    pub sensitive: bool,
    pub discoverable: bool,
    pub tag_id: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCollectionItem {
    pub account_id: i64,
    pub account_local: bool,
    pub activity_uri: Option<String>,
}

impl SavedChanges {
    pub fn relevant(self) -> bool {
        self.name
            || self.description
            || self.language
            || self.sensitive
            || self.discoverable
            || self.tag_id
    }

    pub fn significant(self) -> bool {
        self.name || self.description || self.description_html || self.sensitive || self.tag_id
    }

    pub fn any(self) -> bool {
        self.relevant() || self.description_html
    }
}

pub fn validate(
    attributes: &CollectionAttributes,
    tag_usable: Option<bool>,
    pending_or_accepted_items: i64,
    supported_languages: &[&str],
    on_create: Option<(i64, i64)>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    let local = attributes.local == Some(true);
    let remote = !local;

    if crate::vendor::ruby_string::is_nil_or_blank(attributes.name.as_deref()) {
        errors.push(Error::NameBlank);
    }
    if let Some(name) = &attributes.name {
        if local && name.chars().count() > LOCAL_NAME_LIMIT {
            errors.push(Error::NameTooLong(LOCAL_NAME_LIMIT));
        }
        if remote && name.chars().count() > NAME_LENGTH_HARD_LIMIT {
            errors.push(Error::NameTooLong(NAME_LENGTH_HARD_LIMIT));
        }
    }
    if local {
        if let Some(description) = &attributes.description {
            if description.chars().count() > LOCAL_DESCRIPTION_LIMIT {
                errors.push(Error::DescriptionTooLong(LOCAL_DESCRIPTION_LIMIT));
            }
        }
    }
    if remote {
        if let Some(description_html) = &attributes.description_html {
            if description_html.chars().count() > DESCRIPTION_LENGTH_HARD_LIMIT {
                errors.push(Error::DescriptionHtmlTooLong(DESCRIPTION_LENGTH_HARD_LIMIT));
            }
        }
    }

    if attributes.local.is_none() {
        errors.push(Error::LocalNotIncluded);
    }
    if attributes.sensitive.is_none() {
        errors.push(Error::SensitiveNotIncluded);
    }
    if attributes.discoverable.is_none() {
        errors.push(Error::DiscoverableNotIncluded);
    }

    if remote {
        if crate::vendor::ruby_string::is_nil_or_blank(attributes.uri.as_deref()) {
            errors.push(Error::UriBlank);
        }
        match attributes.original_number_of_items {
            None => {
                errors.push(Error::OriginalNumberOfItemsBlank);
                errors.push(Error::OriginalNumberOfItemsNotANumber);
            }
            Some(count) if count < 0 => errors.push(Error::OriginalNumberOfItemsTooSmall),
            Some(_) => {}
        }
    }

    if local {
        if let Some(language) = &attributes.language {
            if !crate::validators::language::is_valid_locale(language, supported_languages) {
                errors.push(Error::LanguageInvalid);
            }
        }
    }

    if tag_usable == Some(false) {
        errors.push(Error::TagUnusable);
    }

    if local && pending_or_accepted_items > MAX_ITEMS {
        errors.push(Error::TooManyItems(MAX_ITEMS));
    }

    if let Some((existing, limit)) = on_create {
        if local && existing >= limit {
            errors.push(Error::TooManyCollections(limit));
        }
    }

    errors
}

impl Collection {
    pub fn is_remote(&self) -> bool {
        !self.local
    }

    pub fn object_type(&self) -> &'static str {
        "featured_collection"
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collections WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_account_and_uri(
        pool: &PgPool,
        account_id: i64,
        uri: &str,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collections WHERE account_id = $1 AND uri = $2 LIMIT 1"
        )))
        .bind(account_id)
        .bind(uri)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        attributes: &CollectionAttributes,
        items: &[NewCollectionItem],
        supported_languages: &[&str],
        collection_limit: i64,
    ) -> AppResult<(Self, Vec<crate::models::collection_item::CollectionItem>)> {
        let account_id = attributes.account_id.ok_or_else(|| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "account", "required",
                ),
            ])
        })?;
        let tag_usable = match attributes.tag_id {
            Some(tag_id) => match crate::models::tag::TagRow::find(pool, tag_id).await {
                Ok(tag) => Some(tag.is_usable()),
                Err(AppError::NotFound) => None,
                Err(error) => return Err(error),
            },
            None => None,
        };
        let existing: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM collections WHERE account_id = $1")
                .bind(account_id)
                .fetch_one(pool)
                .await?;
        let errors = validate(
            attributes,
            tag_usable,
            items.len() as i64,
            supported_languages,
            Some((existing, collection_limit)),
        );
        if !errors.is_empty() {
            return Err(record_invalid(&errors));
        }

        for (index, item) in items.iter().enumerate() {
            let state = if item.account_local {
                crate::models::collection_item::State::Accepted
            } else {
                crate::models::collection_item::State::Pending
            };
            let item_attributes = crate::models::collection_item::CollectionItemAttributes {
                collection_id: Some(0),
                account_id: Some(item.account_id),
                activity_uri: item.activity_uri.clone(),
                approval_uri: None,
                object_uri: None,
                position: Some(index as i32 + 1),
                state: Some(state.as_i32()),
                uri: None,
            };
            let context = crate::models::collection_item::Context {
                collection_local: attributes.local == Some(true),
                account_local: Some(item.account_local),
                account_taken: false,
            };
            if let Some(error) =
                crate::models::collection_item::validate(&item_attributes, Some(&context)).first()
            {
                return Err(AppError::Validation(error.message().to_owned()));
            }
        }

        let mut transaction = pool.begin().await?;
        let collection = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO collections \
             (account_id, description, description_html, discoverable, item_count, language, \
              local, name, original_number_of_items, sensitive, tag_id, uri, url, \
              created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, \
                     (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(&attributes.description)
        .bind(&attributes.description_html)
        .bind(attributes.discoverable.unwrap_or(false))
        .bind(items.len() as i32)
        .bind(&attributes.language)
        .bind(attributes.local.unwrap_or(false))
        .bind(attributes.name.as_deref().unwrap_or_default())
        .bind(attributes.original_number_of_items)
        .bind(attributes.sensitive.unwrap_or(false))
        .bind(attributes.tag_id)
        .bind(&attributes.uri)
        .bind(&attributes.url)
        .fetch_one(&mut *transaction)
        .await?;

        let mut persisted_items = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let state = if item.account_local {
                crate::models::collection_item::State::Accepted
            } else {
                crate::models::collection_item::State::Pending
            };
            let persisted = sqlx::query_as::<_, crate::models::collection_item::CollectionItem>(
                sqlx::AssertSqlSafe(format!(
                    "INSERT INTO collection_items \
                     (account_id, activity_uri, collection_id, \"position\", state, \
                      created_at, updated_at) \
                     VALUES ($1, $2, $3, $4, $5, (now() AT TIME ZONE 'UTC'), \
                             (now() AT TIME ZONE 'UTC')) \
                     RETURNING {}",
                    crate::models::collection_item::COLUMNS
                )),
            )
            .bind(item.account_id)
            .bind(&item.activity_uri)
            .bind(collection.id)
            .bind(index as i32 + 1)
            .bind(state.as_i32())
            .fetch_one(&mut *transaction)
            .await?;
            persisted_items.push(persisted);
        }
        transaction.commit().await?;
        Ok((collection, persisted_items))
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query(
            "DELETE FROM notifications WHERE activity_type = 'Collection' AND activity_id = $1",
        )
        .bind(self.id)
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM collection_reports WHERE collection_id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM collection_items WHERE collection_id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM collections WHERE id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: &CollectionChanges,
        supported_languages: &[&str],
    ) -> AppResult<(Self, SavedChanges)> {
        let mut candidate = self.clone();
        if let Some(name) = &changes.name {
            candidate.name = name.clone();
        }
        if let Some(description) = &changes.description {
            candidate.description = description.clone();
        }
        if let Some(language) = &changes.language {
            candidate.language = language.clone();
        }
        if let Some(sensitive) = changes.sensitive {
            candidate.sensitive = sensitive;
        }
        if let Some(discoverable) = changes.discoverable {
            candidate.discoverable = discoverable;
        }
        if let Some(tag_id) = changes.tag_id {
            candidate.tag_id = tag_id;
        }

        let saved = SavedChanges {
            name: candidate.name != self.name,
            description: candidate.description != self.description,
            description_html: candidate.description_html != self.description_html,
            language: candidate.language != self.language,
            sensitive: candidate.sensitive != self.sensitive,
            discoverable: candidate.discoverable != self.discoverable,
            tag_id: candidate.tag_id != self.tag_id,
        };
        if !saved.any() {
            return Ok((self.clone(), saved));
        }

        let attributes = CollectionAttributes {
            account_id: Some(candidate.account_id),
            name: Some(candidate.name.clone()),
            description: candidate.description.clone(),
            description_html: candidate.description_html.clone(),
            local: Some(candidate.local),
            sensitive: Some(candidate.sensitive),
            discoverable: Some(candidate.discoverable),
            uri: candidate.uri.clone(),
            original_number_of_items: candidate.original_number_of_items,
            language: candidate.language.clone(),
            tag_id: candidate.tag_id,
            url: candidate.url.clone(),
        };
        let tag_usable = match candidate.tag_id {
            Some(tag_id) => match crate::models::tag::TagRow::find(pool, tag_id).await {
                Ok(tag) => Some(tag.is_usable()),
                Err(AppError::NotFound) => None,
                Err(error) => return Err(error),
            },
            None => None,
        };
        let item_count = self.pending_or_accepted_item_count(pool).await?;
        let errors = validate(
            &attributes,
            tag_usable,
            item_count,
            supported_languages,
            None,
        );
        if !errors.is_empty() {
            return Err(record_invalid(&errors));
        }

        let updated = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE collections SET name = $2, description = $3, language = $4, sensitive = $5, \
             discoverable = $6, tag_id = $7, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(&candidate.name)
        .bind(&candidate.description)
        .bind(&candidate.language)
        .bind(candidate.sensitive)
        .bind(candidate.discoverable)
        .bind(candidate.tag_id)
        .fetch_one(pool)
        .await?;
        Ok((updated, saved))
    }

    pub async fn tag_name(&self, pool: &PgPool) -> AppResult<Option<String>> {
        let Some(tag_id) = self.tag_id else {
            return Ok(None);
        };
        match crate::models::tag::TagRow::find(pool, tag_id).await {
            Ok(tag) => Ok(Some(tag.formatted_name())),
            Err(AppError::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn discoverable(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collections WHERE discoverable = TRUE ORDER BY id DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn local(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collections WHERE local = TRUE ORDER BY id DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn items_for(
        &self,
        pool: &PgPool,
        viewer_account_id: Option<i64>,
    ) -> AppResult<Vec<crate::models::collection_item::CollectionItem>> {
        crate::models::collection_item::CollectionItem::for_viewer(
            pool,
            self.id,
            self.account_id,
            viewer_account_id,
        )
        .await
    }

    pub async fn pending_or_accepted_item_count(&self, pool: &PgPool) -> AppResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COUNT(*) FROM collection_items \
             WHERE collection_id = $1 AND state IN (0, 1)",
        )
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteCollectionAttributes {
    pub name: String,
    pub description_html: Option<String>,
    pub language: Option<String>,
    pub sensitive: bool,
    pub discoverable: bool,
    pub original_number_of_items: i32,
    pub tag_id: Option<i64>,
    pub url: Option<String>,
}

pub async fn upsert_remote(
    pool: &PgPool,
    account_id: i64,
    uri: &str,
    attributes: &RemoteCollectionAttributes,
) -> AppResult<(Collection, SavedChanges, bool)> {
    let before = sqlx::query_as::<_, Collection>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM collections WHERE uri = $1"
    )))
    .bind(uri)
    .fetch_optional(pool)
    .await?;

    let saved = sqlx::query_as::<_, Collection>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO collections (account_id, uri, local, name, description_html, language, \
         sensitive, discoverable, original_number_of_items, tag_id, url, created_at, updated_at) \
         VALUES ($1, $2, FALSE, $3, $4, $5, $6, $7, $8, $9, $10, (now() AT TIME ZONE 'UTC'), \
                 (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (uri) WHERE uri IS NOT NULL DO UPDATE SET account_id = EXCLUDED.account_id, local = FALSE, \
             name = EXCLUDED.name, description_html = EXCLUDED.description_html, \
             language = EXCLUDED.language, sensitive = EXCLUDED.sensitive, \
             discoverable = EXCLUDED.discoverable, \
             original_number_of_items = EXCLUDED.original_number_of_items, \
             tag_id = EXCLUDED.tag_id, url = EXCLUDED.url, \
             updated_at = (now() AT TIME ZONE 'UTC') \
         RETURNING {COLUMNS}"
    )))
    .bind(account_id)
    .bind(uri)
    .bind(&attributes.name)
    .bind(&attributes.description_html)
    .bind(&attributes.language)
    .bind(attributes.sensitive)
    .bind(attributes.discoverable)
    .bind(attributes.original_number_of_items)
    .bind(attributes.tag_id)
    .bind(&attributes.url)
    .fetch_one(pool)
    .await?;

    let changes = match &before {
        None => SavedChanges::default(),
        Some(before) => SavedChanges {
            name: before.name != saved.name,
            description: before.description != saved.description,
            description_html: before.description_html != saved.description_html,
            language: before.language != saved.language,
            sensitive: before.sensitive != saved.sensitive,
            discoverable: before.discoverable != saved.discoverable,
            tag_id: before.tag_id != saved.tag_id,
        },
    };

    Ok((saved, changes, before.is_none()))
}
