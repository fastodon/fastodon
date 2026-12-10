use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const TEXT_SIZE_LIMIT: usize = 300;

pub const COLUMNS: &str = "id, created_at, deleted_at, hint, priority, text, updated_at";

pub const TRANSLATION_COLUMNS: &str = "id, created_at, hint, language, rule_id, text, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Rule {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub deleted_at: Option<NaiveDateTime>,
    pub hint: String,
    pub priority: i32,
    pub text: String,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RuleTranslation {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub hint: String,
    pub language: String,
    pub rule_id: i64,
    pub text: String,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TextBlank,
    TextTooLong,
}

pub const MODEL_NAME: &str = "rule";
pub const TRANSLATION_MODEL_NAME: &str = "rule_translation";

impl Error {
    pub fn attribute(self) -> &'static str {
        "text"
    }
}

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::TextBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "text", "blank")
            }
            Self::TextTooLong => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "text", "too_long",
            )
            .counting(TEXT_SIZE_LIMIT as i64),
        }
    }
}

pub fn validate(text: Option<&str>) -> Vec<Error> {
    let mut errors = Vec::new();
    if text.is_none_or(is_blank) {
        errors.push(Error::TextBlank);
    }
    if text.is_some_and(|text| text.chars().count() > TEXT_SIZE_LIMIT) {
        errors.push(Error::TextTooLong);
    }
    errors
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationError {
    LanguageBlank,
    LanguageTaken,
    TextBlank,
    TextTooLong,
}

impl TranslationError {
    pub fn attribute(self) -> &'static str {
        match self {
            Self::LanguageBlank | Self::LanguageTaken => "language",
            Self::TextBlank | Self::TextTooLong => "text",
        }
    }
}

impl crate::app::lib::validation_error_formatter::ToEntry for TranslationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::LanguageBlank => crate::app::lib::validation_error_formatter::Entry::new(
                TRANSLATION_MODEL_NAME,
                "language",
                "blank",
            ),
            Self::LanguageTaken => crate::app::lib::validation_error_formatter::Entry::new(
                TRANSLATION_MODEL_NAME,
                "language",
                "taken",
            ),
            Self::TextBlank => crate::app::lib::validation_error_formatter::Entry::new(
                TRANSLATION_MODEL_NAME,
                "text",
                "blank",
            ),
            Self::TextTooLong => crate::app::lib::validation_error_formatter::Entry::new(
                TRANSLATION_MODEL_NAME,
                "text",
                "too_long",
            )
            .counting(TEXT_SIZE_LIMIT as i64),
        }
    }
}

pub fn validate_translation(
    language: Option<&str>,
    text: Option<&str>,
    language_taken: bool,
) -> Vec<TranslationError> {
    let mut errors = Vec::new();
    if language.is_none_or(is_blank) {
        errors.push(TranslationError::LanguageBlank);
    }
    if language_taken {
        errors.push(TranslationError::LanguageTaken);
    }
    if text.is_none_or(is_blank) {
        errors.push(TranslationError::TextBlank);
    }
    if text.is_some_and(|text| text.chars().count() > TEXT_SIZE_LIMIT) {
        errors.push(TranslationError::TextTooLong);
    }
    errors
}

pub fn locale_language(locale: &str) -> Option<&str> {
    if locale.is_empty() {
        None
    } else {
        locale.split('-').next()
    }
}

pub fn reordered(ordered_ids: &[i64], id: i64, offset: i64) -> Vec<i64> {
    let Some(position) = ordered_ids.iter().position(|value| *value == id) else {
        return ordered_ids.to_vec();
    };
    let mut rules: Vec<i64> = ordered_ids.to_vec();
    rules.remove(position);
    let target = position as i64 + offset;
    let target = target.clamp(0, rules.len() as i64) as usize;
    rules.insert(target, id);
    rules
}

impl Rule {
    pub fn is_discarded(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM rules WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn ordered(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM rules WHERE deleted_at IS NULL \
             ORDER BY priority ASC, id ASC"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn translations(&self, pool: &PgPool) -> AppResult<Vec<RuleTranslation>> {
        Ok(
            sqlx::query_as::<_, RuleTranslation>(sqlx::AssertSqlSafe(format!(
                "SELECT {TRANSLATION_COLUMNS} FROM rule_translations \
             WHERE rule_id = $1 ORDER BY language ASC"
            )))
            .bind(self.id)
            .fetch_all(pool)
            .await?,
        )
    }

    pub async fn translation_for(&self, pool: &PgPool, locale: &str) -> AppResult<RuleTranslation> {
        let found = match locale_language(locale) {
            Some(language) => {
                sqlx::query_as::<_, RuleTranslation>(sqlx::AssertSqlSafe(format!(
                    "SELECT {TRANSLATION_COLUMNS} FROM rule_translations \
                     WHERE rule_id = $1 AND language = $2 \
                     ORDER BY LENGTH(language) DESC LIMIT 1"
                )))
                .bind(self.id)
                .bind(language)
                .fetch_optional(pool)
                .await?
            }
            None => None,
        };

        Ok(found.unwrap_or_else(|| RuleTranslation {
            id: 0,
            created_at: self.created_at,
            hint: self.hint.clone(),
            language: locale.to_owned(),
            rule_id: self.id,
            text: self.text.clone(),
            updated_at: self.updated_at,
        }))
    }

    pub async fn move_by(&self, pool: &PgPool, offset: i64) -> AppResult<()> {
        let ordered_ids: Vec<i64> = Self::ordered(pool)
            .await?
            .into_iter()
            .map(|rule| rule.id)
            .collect();
        let wanted = reordered(&ordered_ids, self.id, offset);

        let mut transaction = pool.begin().await?;
        for (index, id) in wanted.iter().enumerate() {
            sqlx::query(
                "UPDATE rules SET priority = $2, updated_at = (now() AT TIME ZONE 'UTC') \
                 WHERE id = $1 AND priority <> $2",
            )
            .bind(id)
            .bind(index as i32)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn discard(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query(
            "UPDATE rules SET deleted_at = (now() AT TIME ZONE 'UTC'), \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 AND deleted_at IS NULL",
        )
        .bind(self.id)
        .execute(pool)
        .await?;
        Ok(())
    }

    pub async fn undiscard(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query(
            "UPDATE rules SET deleted_at = NULL, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 AND deleted_at IS NOT NULL",
        )
        .bind(self.id)
        .execute(pool)
        .await?;
        Ok(())
    }

    pub fn facts(
        &self,
        translations: &[RuleTranslation],
    ) -> crate::app::serializers::rest_serializer::Rule {
        crate::app::serializers::rest_serializer::Rule {
            id: self.id,
            text: Some(self.text.clone()),
            hint: Some(self.hint.clone()),
            translations: translations
                .iter()
                .map(
                    |translation| crate::app::serializers::rest_serializer::RuleTranslation {
                        language: translation.language.clone(),
                        text: Some(translation.text.clone()),
                        hint: Some(translation.hint.clone()),
                    },
                )
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranslationInput {
    pub id: Option<i64>,
    pub language: Option<String>,
    pub text: Option<String>,
    pub hint: Option<String>,
    pub destroy: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleInput {
    pub text: Option<String>,
    pub hint: Option<String>,
    pub priority: Option<i32>,
    pub translations: Vec<TranslationInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Skip,
    Build,
    Update,
    Destroy,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Invalid {
    pub rule: Vec<Error>,
    pub translations: Vec<(usize, Vec<TranslationError>)>,
}

impl Invalid {
    pub fn is_empty(&self) -> bool {
        self.rule.is_empty() && self.translations.is_empty()
    }

    pub fn count(&self) -> usize {
        self.rule.len()
            + self
                .translations
                .iter()
                .map(|(_, errors)| errors.len())
                .sum::<usize>()
    }
}

pub enum Saved {
    Ok(Rule),
    Invalid(Invalid),
}

pub fn nested_action(input: &TranslationInput, exists: bool) -> Action {
    if input.id.is_none() {
        if input.destroy || crate::vendor::ruby_string::is_nil_or_blank(input.text.as_deref()) {
            Action::Skip
        } else {
            Action::Build
        }
    } else if input.destroy {
        Action::Destroy
    } else if !exists || crate::vendor::ruby_string::is_nil_or_blank(input.text.as_deref()) {
        Action::Skip
    } else {
        Action::Update
    }
}

impl Rule {
    pub async fn create(pool: &PgPool, input: &RuleInput) -> AppResult<Saved> {
        let mut invalid = Invalid {
            rule: validate(input.text.as_deref()),
            translations: Vec::new(),
        };

        let mut kept: Vec<(usize, &TranslationInput)> = Vec::new();
        for (index, translation) in input.translations.iter().enumerate() {
            if nested_action(translation, false) == Action::Build {
                kept.push((index, translation));
            }
        }
        validate_kept(&mut invalid, &kept, &[]);

        if !invalid.is_empty() {
            return Ok(Saved::Invalid(invalid));
        }

        let mut transaction = pool.begin().await?;
        let rule = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO rules (text, hint, priority, created_at, updated_at) \
             VALUES ($1, $2, $3, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(input.text.as_deref().unwrap_or_default())
        .bind(input.hint.as_deref().unwrap_or_default())
        .bind(input.priority.unwrap_or(0))
        .fetch_one(&mut *transaction)
        .await?;

        for (_, translation) in &kept {
            insert_translation(&mut transaction, rule.id, translation).await?;
        }
        transaction.commit().await?;

        Ok(Saved::Ok(rule))
    }

    pub async fn update(&self, pool: &PgPool, input: &RuleInput) -> AppResult<Saved> {
        let existing = self.translations(pool).await?;

        let mut invalid = Invalid {
            rule: validate(input.text.as_deref()),
            translations: Vec::new(),
        };

        let mut kept: Vec<(usize, &TranslationInput)> = Vec::new();
        let mut destroyed: Vec<i64> = Vec::new();
        let mut touched: Vec<i64> = Vec::new();
        for (index, translation) in input.translations.iter().enumerate() {
            let exists = translation
                .id
                .is_some_and(|id| existing.iter().any(|record| record.id == id));
            match nested_action(translation, exists) {
                Action::Build => kept.push((index, translation)),
                Action::Update => {
                    kept.push((index, translation));
                    touched.push(translation.id.unwrap_or_default());
                }
                Action::Destroy => {
                    if let Some(id) = translation.id.filter(|_| exists) {
                        destroyed.push(id);
                    }
                }
                Action::Skip => {}
            }
        }

        let untouched: Vec<(i64, String)> = existing
            .iter()
            .filter(|record| !destroyed.contains(&record.id) && !touched.contains(&record.id))
            .map(|record| (record.id, record.language.clone()))
            .collect();
        validate_kept(&mut invalid, &kept, &untouched);

        if !invalid.is_empty() {
            return Ok(Saved::Invalid(invalid));
        }

        let mut transaction = pool.begin().await?;
        let rule = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE rules SET text = $2, hint = $3, priority = $4, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(input.text.as_deref().unwrap_or_default())
        .bind(input.hint.as_deref().unwrap_or_default())
        .bind(input.priority.unwrap_or(self.priority))
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::NotFound)?;

        for id in &destroyed {
            sqlx::query("DELETE FROM rule_translations WHERE id = $1 AND rule_id = $2")
                .bind(id)
                .bind(self.id)
                .execute(&mut *transaction)
                .await?;
        }

        for (_, translation) in &kept {
            match translation.id {
                Some(id) => {
                    sqlx::query(
                        "UPDATE rule_translations SET language = $3, text = $4, hint = $5, \
                         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 AND rule_id = $2",
                    )
                    .bind(id)
                    .bind(self.id)
                    .bind(translation.language.as_deref().unwrap_or_default())
                    .bind(translation.text.as_deref().unwrap_or_default())
                    .bind(translation.hint.as_deref().unwrap_or_default())
                    .execute(&mut *transaction)
                    .await?;
                }
                None => insert_translation(&mut transaction, self.id, translation).await?,
            }
        }
        transaction.commit().await?;

        Ok(Saved::Ok(rule))
    }
}

fn validate_kept(
    invalid: &mut Invalid,
    kept: &[(usize, &TranslationInput)],
    untouched: &[(i64, String)],
) {
    for (position, (index, translation)) in kept.iter().enumerate() {
        let language = translation.language.as_deref();
        let taken = language.is_some_and(|language| {
            untouched.iter().any(|(_, other)| other == language)
                || kept
                    .iter()
                    .take(position)
                    .any(|(_, other)| other.language.as_deref() == Some(language))
        });
        let errors = validate_translation(language, translation.text.as_deref(), taken);
        if !errors.is_empty() {
            invalid.translations.push((*index, errors));
        }
    }
}

async fn insert_translation(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    rule_id: i64,
    translation: &TranslationInput,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO rule_translations (rule_id, language, text, hint, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(rule_id)
    .bind(translation.language.as_deref().unwrap_or_default())
    .bind(translation.text.as_deref().unwrap_or_default())
    .bind(translation.hint.as_deref().unwrap_or_default())
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

impl RuleTranslation {
    pub async fn languages(pool: &PgPool) -> AppResult<Vec<String>> {
        let mut languages: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT rule_translations.language FROM rule_translations \
             INNER JOIN rules ON rules.id = rule_translations.rule_id \
             WHERE rules.deleted_at IS NULL",
        )
        .fetch_all(pool)
        .await?;
        languages.sort_unstable();
        Ok(languages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::validation_error_formatter::ToEntry;

    #[test]
    fn the_text_validator_reports_what_rails_reports() {
        assert!(validate(Some("Be nice")).is_empty());
        assert_eq!(validate(None), vec![Error::TextBlank]);
        assert_eq!(validate(Some("  ")), vec![Error::TextBlank]);
        assert_eq!(
            validate(Some(&"a".repeat(TEXT_SIZE_LIMIT + 1))),
            vec![Error::TextTooLong]
        );
        assert!(validate(Some(&"é".repeat(TEXT_SIZE_LIMIT))).is_empty());
        assert_eq!(
            Error::TextTooLong.message(),
            "Text is too long (maximum is 300 characters)"
        );
    }

    #[test]
    fn a_translation_carries_both_the_blank_and_the_taken_error() {
        assert!(validate_translation(Some("en"), Some("Be nice"), false).is_empty());
        assert_eq!(
            validate_translation(Some(""), Some(""), true),
            vec![
                TranslationError::LanguageBlank,
                TranslationError::LanguageTaken,
                TranslationError::TextBlank,
            ]
        );
        assert_eq!(
            validate_translation(Some("en"), Some(&"a".repeat(TEXT_SIZE_LIMIT + 1)), false),
            vec![TranslationError::TextTooLong]
        );
    }

    #[test]
    fn a_locale_matches_on_its_primary_subtag_only() {
        assert_eq!(locale_language("en"), Some("en"));
        assert_eq!(locale_language("en-GB"), Some("en"));
        assert_eq!(locale_language("sr-Latn"), Some("sr"));
        assert_eq!(locale_language("-en"), Some(""));
        assert_eq!(locale_language(""), None);
    }

    #[test]
    fn reordering_moves_one_rule_and_clamps_at_both_ends() {
        let ids = [10, 20, 30, 40];
        assert_eq!(reordered(&ids, 30, -1), vec![10, 30, 20, 40]);
        assert_eq!(reordered(&ids, 30, 1), vec![10, 20, 40, 30]);
        assert_eq!(reordered(&ids, 10, -1), vec![10, 20, 30, 40]);
        assert_eq!(reordered(&ids, 40, 1), vec![10, 20, 30, 40]);
        assert_eq!(reordered(&ids, 99, 1), vec![10, 20, 30, 40]);
    }
}
