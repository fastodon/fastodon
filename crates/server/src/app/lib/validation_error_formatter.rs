use serde_json::{Map, Value};

use crate::vendor::active_model_i18n;
use crate::vendor::ruby_string;

pub use crate::app::controllers::concerns::localized::current_locale_from_process as current_locale;

pub fn t(key: &str, replacements: &[(&str, String)]) -> String {
    active_model_i18n::translate(&current_locale(), key, replacements, None)
}

pub fn validation(entries: &[Entry]) -> crate::error::AppError {
    let locale = current_locale();
    crate::error::AppError::Validation(
        entries
            .iter()
            .map(|entry| entry.full_message(&locale))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// `raise ActiveRecord::RecordInvalid` keeping `entries`, for forms that show them by field.
pub fn record_invalid(entries: &[Entry]) -> crate::error::AppError {
    let model = entries.first().map_or("", |entry| entry.model.as_str());
    crate::error::AppError::RecordInvalid(ValidationError::record_invalid(model, entries))
}

/// The one validation error `kind` on `model`'s `attribute`.
pub fn error(model: &str, attribute: &str, kind: &str) -> crate::error::AppError {
    validation(&[Entry::new(model, attribute, kind)])
}

/// The one validation error `kind` on `model`'s `attribute`, raised as `RecordInvalid`.
pub fn record_invalid_error(model: &str, attribute: &str, kind: &str) -> crate::error::AppError {
    record_invalid(&[Entry::new(model, attribute, kind)])
}

/// A unique-index violation on `model`'s `attribute` as its "taken" validation error,
/// any other database error as itself.
pub fn taken_on_unique(
    model: &'static str,
    attribute: &'static str,
) -> impl Fn(sqlx::Error) -> crate::error::AppError {
    move |db_error| {
        if crate::error::is_unique_violation(&db_error) {
            error(model, attribute, "taken")
        } else {
            crate::error::AppError::Db(db_error)
        }
    }
}

pub trait ToEntry: Copy {
    fn entry(self) -> Entry;

    fn message(self) -> String {
        self.entry().full_message(&current_locale())
    }

    fn attribute_message(self) -> String {
        self.entry().message(&current_locale())
    }
}

pub fn validation_if_any<E: ToEntry>(errors: &[E]) -> Option<crate::error::AppError> {
    if errors.is_empty() {
        None
    } else {
        Some(validation(
            &errors
                .iter()
                .copied()
                .map(ToEntry::entry)
                .collect::<Vec<_>>(),
        ))
    }
}

pub fn record_invalid_message(locale: &str, errors: &str) -> String {
    let template = active_model_i18n::lookup(locale, "activerecord.errors.messages.record_invalid")
        .or_else(|| active_model_i18n::lookup(locale, "errors.messages.record_invalid"))
        .unwrap_or("Validation failed: %{errors}");
    crate::vendor::i18n::interpolate(template, &[("errors", errors.to_owned())])
}

#[derive(Debug, Clone)]
pub struct AttributeErrors {
    pub attribute: String,
    pub errors: Vec<String>,
    pub messages: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub model: String,
    pub attribute: String,
    pub base: String,
    pub reported: String,
    pub error: String,
    pub replacements: Vec<(String, String)>,
    pub count: Option<i64>,
    pub human_size: Option<i64>,
    pub attribute_of: Option<(String, String)>,
    pub direct_key: Option<String>,
    pub error_is_message: bool,
    pub literal: Option<String>,
}

impl Entry {
    pub fn new(model: &str, attribute: &str, error: &str) -> Self {
        Self {
            model: model.to_owned(),
            attribute: attribute.to_owned(),
            base: model.to_owned(),
            reported: attribute.to_owned(),
            error: error.to_owned(),
            replacements: Vec::new(),
            count: None,
            human_size: None,
            attribute_of: None,
            direct_key: None,
            error_is_message: false,
            literal: None,
        }
    }

    pub fn base_message(model: &str, key: &str) -> Self {
        Self::key(model, "base", key)
    }

    pub fn key(model: &str, attribute: &str, key: &str) -> Self {
        Self {
            direct_key: Some(key.to_owned()),
            error_is_message: true,
            ..Self::new(model, attribute, key)
        }
    }

    pub fn literal(model: &str, attribute: &str, error: &str, message: &str) -> Self {
        Self {
            literal: Some(message.to_owned()),
            ..Self::new(model, attribute, error)
        }
    }

    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.replacements.push((name.to_owned(), value.into()));
        self
    }

    pub fn on(mut self, base: &str) -> Self {
        self.base = base.to_owned();
        self
    }

    pub fn reported_as(mut self, attribute: &str) -> Self {
        self.reported = attribute.to_owned();
        self
    }

    pub fn nested(mut self, base: &str, association: &str) -> Self {
        self.base = base.to_owned();
        self.reported = format!("{association}.{}", self.attribute);
        self
    }

    pub fn counting(mut self, count: i64) -> Self {
        self.count = Some(count);
        self
    }

    pub fn attribute_of(mut self, model: &str, attribute: &str) -> Self {
        self.attribute_of = Some((model.to_owned(), attribute.to_owned()));
        self
    }

    pub fn human_size(mut self, bytes: i64) -> Self {
        self.human_size = Some(bytes);
        self
    }

    pub fn error_type(&self, locale: &str) -> String {
        if self.error_is_message {
            self.message(locale)
        } else {
            self.error.clone()
        }
    }

    pub fn message(&self, locale: &str) -> String {
        match &self.literal {
            Some(message) => message.clone(),
            None => {
                let mut replacements: Vec<(&str, String)> = self
                    .replacements
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.clone()))
                    .collect();
                if let Some((model, attribute)) = &self.attribute_of {
                    replacements.push((
                        "attribute",
                        active_model_i18n::human_attribute_name(locale, model, attribute),
                    ));
                }
                if let Some(bytes) = self.human_size {
                    replacements.push((
                        "count",
                        crate::vendor::number_helper::number_to_human_size_for_locale(
                            bytes, locale,
                        )
                        .unwrap_or_else(|| bytes.to_string()),
                    ));
                }
                if let Some(key) = &self.direct_key {
                    if let Some(count) = self.count {
                        replacements.push(("count", count.to_string()));
                    }
                    return active_model_i18n::translate(locale, key, &replacements, self.count);
                }
                active_model_i18n::message(
                    locale,
                    &self.model,
                    &self.attribute,
                    &self.error,
                    &replacements,
                    self.count,
                )
            }
        }
    }

    pub fn full_message(&self, locale: &str) -> String {
        active_model_i18n::full_message(locale, &self.base, &self.reported, &self.message(locale))
    }
}

#[derive(Debug, Clone, Default)]
pub struct ValidationError {
    pub model: String,
    pub entries: Vec<Entry>,
    pub aliases: Vec<(String, String)>,
    pub rendered_error: Option<String>,
}

impl ValidationError {
    pub fn record_invalid(model: &str, entries: &[Entry]) -> Self {
        Self {
            model: model.to_owned(),
            entries: entries.to_vec(),
            aliases: Vec::new(),
            rendered_error: None,
        }
    }

    pub fn rendered(model: &str, error: &str, details: &[AttributeErrors]) -> Self {
        let entries = details
            .iter()
            .flat_map(|group| {
                group
                    .errors
                    .iter()
                    .zip(&group.messages)
                    .map(|(kind, message)| Entry::literal(model, &group.attribute, kind, message))
            })
            .collect::<Vec<_>>();
        Self {
            rendered_error: Some(error.to_owned()),
            ..Self::record_invalid(model, &entries)
        }
    }

    /// `errors[attribute]`: the messages on one attribute, in `locale`.
    pub fn messages_for(&self, attribute: &str, locale: &str) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| entry.reported == attribute)
            .map(|entry| entry.message(locale))
            .collect()
    }

    /// `errors.full_messages` in `locale`.
    pub fn full_messages(&self, locale: &str) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.full_message(locale))
            .collect()
    }

    pub fn with_aliases(mut self, aliases: Vec<(String, String)>) -> Self {
        self.aliases = aliases;
        self
    }

    fn alias_for<'a>(&'a self, attribute: &'a str) -> &'a str {
        self.aliases
            .iter()
            .find(|(name, _)| name == attribute)
            .map_or(attribute, |(_, alias)| alias.as_str())
    }

    pub fn error(&self, locale: &str) -> String {
        if let Some(error) = &self.rendered_error {
            return error.clone();
        }
        let errors = self
            .entries
            .iter()
            .map(|entry| entry.full_message(locale))
            .collect::<Vec<_>>()
            .join(", ");
        record_invalid_message(locale, &errors)
    }

    pub fn details(&self, locale: &str) -> Vec<AttributeErrors> {
        let mut details: Vec<AttributeErrors> = Vec::new();
        for entry in &self.entries {
            let message = entry.message(locale);
            match details
                .iter_mut()
                .find(|group| group.attribute == entry.reported)
            {
                Some(group) => {
                    group.errors.push(entry.error_type(locale));
                    group.messages.push(message);
                }
                None => details.push(AttributeErrors {
                    attribute: entry.reported.clone(),
                    errors: vec![entry.error_type(locale)],
                    messages: vec![message],
                }),
            }
        }
        details
    }

    pub fn as_json(&self, locale: &str) -> Value {
        let mut details = Map::new();
        for attribute in self.details(locale) {
            let entries = attribute
                .errors
                .iter()
                .enumerate()
                .map(|(index, error_type)| {
                    let description = attribute
                        .messages
                        .get(index)
                        .map_or(Value::Null, |m| Value::String(m.clone()));
                    let mut entry = Map::new();
                    entry.insert(
                        "error".to_owned(),
                        Value::String(format!("ERR_{}", ruby_string::upcase(error_type))),
                    );
                    entry.insert("description".to_owned(), description);
                    Value::Object(entry)
                })
                .collect();
            details.insert(
                self.alias_for(&attribute.attribute).to_owned(),
                Value::Array(entries),
            );
        }

        let mut root = Map::new();
        root.insert("error".to_owned(), Value::String(self.error(locale)));
        root.insert("details".to_owned(), Value::Object(details));
        Value::Object(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> ValidationError {
        ValidationError::record_invalid(
            "user",
            &[
                Entry::new("account", "username", "blank").nested("user", "account"),
                Entry::new("account", "username", "too_long")
                    .counting(30)
                    .nested("user", "account"),
                Entry::new("user", "email", "invalid"),
            ],
        )
        .with_aliases(vec![("email".to_owned(), "email_address".to_owned())])
    }

    #[test]
    fn shapes_details_with_err_prefix_and_alias() {
        assert_eq!(
            sample().as_json("en"),
            json!({
                "error": "Validation failed: Username can't be blank, Username is too long (maximum is 30 characters), E-mail address is invalid",
                "details": {
                    "account.username": [
                        {"error": "ERR_BLANK", "description": "can't be blank"},
                        {"error": "ERR_TOO_LONG", "description": "is too long (maximum is 30 characters)"}
                    ],
                    "email_address": [
                        {"error": "ERR_INVALID", "description": "is invalid"}
                    ]
                }
            })
        );
    }

    #[test]
    fn the_locale_reaches_the_message_the_prefix_and_the_attribute_name() {
        let json = sample().as_json("fr");
        assert_eq!(
            json["error"],
            json!(
                "La validation a échoué : Nom d’utilisateur·ice doit être rempli(e), Nom d’utilisateur·ice est trop long (pas plus de 30 caractères), Adresse de courriel n'est pas valide"
            )
        );
        assert_eq!(
            json["details"]["email_address"][0]["description"],
            json!("n'est pas valide")
        );
    }

    #[test]
    fn key_order_follows_details_insertion() {
        let error = ValidationError::record_invalid(
            "account",
            &[
                Entry::new("account", "zeta", "blank"),
                Entry::new("account", "alpha", "blank"),
            ],
        );
        let json = error.as_json("en");
        let keys: Vec<&str> = json["details"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["zeta", "alpha"]);
    }

    #[test]
    fn a_literal_message_bypasses_the_translation_tables() {
        let error = ValidationError::record_invalid(
            "account",
            &[Entry::literal(
                "account",
                "attribution_domains",
                "invalid_domain_on_line",
                "bad domain is not a valid domain name",
            )],
        );
        assert_eq!(
            error.error("fr"),
            "La validation a échoué : Attribution domains bad domain is not a valid domain name"
        );
    }
}
