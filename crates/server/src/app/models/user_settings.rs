use indexmap::IndexMap;
use sqlx::PgPool;
use thiserror::Error as ThisError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Str(String),
    Absent,
}

impl Value {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Boolean,
    String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefaultSpec {
    Bool(bool),
    Str(&'static str),
    Nil,
    DynamicTheme,
    DynamicNoindex,
}

struct Spec {
    name: &'static str,
    namespace: Option<&'static str>,
    default: DefaultSpec,
    allowed: Option<&'static [&'static str]>,
}

const fn s(name: &'static str, default: DefaultSpec) -> Spec {
    Spec {
        name,
        namespace: None,
        default,
        allowed: None,
    }
}

const fn ns(namespace: &'static str, name: &'static str, default: DefaultSpec) -> Spec {
    Spec {
        name,
        namespace: Some(namespace),
        default,
        allowed: None,
    }
}

const fn allow(mut spec: Spec, allowed: &'static [&'static str]) -> Spec {
    spec.allowed = Some(allowed);
    spec
}

use DefaultSpec::{Bool, DynamicNoindex, DynamicTheme, Nil, Str};

static SPECS: &[Spec] = &[
    s("always_send_emails", Bool(false)),
    s("aggregate_reblogs", Bool(true)),
    s("theme", DynamicTheme),
    s("noindex", DynamicNoindex),
    s("show_application", Bool(true)),
    s("default_language", Nil),
    s("default_sensitive", Bool(false)),
    allow(
        s("default_privacy", Nil),
        &["public", "unlisted", "private"],
    ),
    allow(
        s("default_quote_policy", Str("public")),
        &["public", "followers", "nobody"],
    ),
    s("email_subscriptions", Bool(false)),
    s("display_own_boosts", Bool(false)),
    s("display_own_posts", Bool(true)),
    ns("web", "advanced_layout", Bool(false)),
    ns("web", "trends", Bool(true)),
    ns("web", "use_blurhash", Bool(true)),
    ns("web", "use_pending_items", Bool(false)),
    ns("web", "use_system_font", Bool(false)),
    ns("web", "use_system_scrollbars", Bool(false)),
    ns("web", "disable_swiping", Bool(false)),
    ns("web", "disable_hover_cards", Bool(false)),
    ns("web", "delete_modal", Bool(true)),
    ns("web", "reblog_modal", Bool(false)),
    ns("web", "quick_boosting", Bool(false)),
    ns("web", "missing_alt_text_modal", Bool(true)),
    ns("web", "reduce_motion", Bool(false)),
    ns("web", "expand_content_warnings", Bool(false)),
    allow(
        ns("web", "display_media", Str("default")),
        &["hide_all", "default", "show_all"],
    ),
    ns("web", "auto_play", Bool(false)),
    allow(
        ns("web", "emoji_style", Str("auto")),
        &["auto", "native", "twemoji"],
    ),
    allow(
        ns("web", "color_scheme", Str("auto")),
        &["auto", "light", "dark"],
    ),
    allow(ns("web", "contrast", Str("auto")), &["auto", "high"]),
    ns("web", "theme_color", Str("indigo")),
    ns("web", "show_stats_in_feed", Bool(true)),
    ns("notification_emails", "follow", Bool(true)),
    ns("notification_emails", "reblog", Bool(false)),
    ns("notification_emails", "favourite", Bool(false)),
    ns("notification_emails", "mention", Bool(true)),
    ns("notification_emails", "quote", Bool(true)),
    ns("notification_emails", "follow_request", Bool(true)),
    ns("notification_emails", "report", Bool(true)),
    ns("notification_emails", "pending_account", Bool(true)),
    ns("notification_emails", "trends", Bool(true)),
    ns("notification_emails", "appeal", Bool(true)),
    allow(
        ns("notification_emails", "software_updates", Str("critical")),
        &["none", "critical", "patch", "all"],
    ),
    ns("notification_emails", "end_of_support", Bool(true)),
    ns("notification_emails", "moderation_suggestions", Bool(true)),
    ns("interactions", "must_be_follower", Bool(false)),
    ns("interactions", "must_be_following", Bool(false)),
    ns("interactions", "must_be_following_dm", Bool(false)),
];

const INVERSE_ALIAS: (&str, &str) = ("indexable", "noindex");
const INVERSE_ALIAS_FOLLOWS: &str = "display_own_posts";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    UnknownKey(String),
    InvalidValue { key: String, value: String },
}

#[derive(Debug, ThisError)]
pub enum PersistenceError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("user {0} does not exist")]
    UserNotFound(i64),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error("invalid JSON in users.settings: {0}")]
    UserJson(#[from] serde_json::Error),
    #[error("users.settings must be a JSON object")]
    UserJsonShape,
    #[error("unsupported value for user setting {key}: {value}")]
    UserValue {
        key: String,
        value: serde_json::Value,
    },
    #[error("invalid YAML in Setting.{key}: {source}")]
    GlobalYaml {
        key: String,
        #[source]
        source: serde_yaml::Error,
    },
    #[error("unsupported value for Setting.{key}")]
    GlobalValue { key: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub lookup: String,
    pub key: String,
    pub namespace: Option<String>,
    pub default: Value,
    pub value_type: Type,
    pub allowed: Option<Vec<String>>,
    pub inverted: bool,
}

pub struct UserSettings {
    definitions: Vec<Definition>,
    hash: IndexMap<String, Value>,
}

fn json_value(value: &Value) -> serde_json::Value {
    match value {
        Value::Bool(value) => serde_json::Value::Bool(*value),
        Value::Str(value) => serde_json::Value::String(value.clone()),
        Value::Absent => serde_json::Value::Null,
    }
}

impl UserSettings {
    pub fn new(theme_default: &str, noindex_default: bool) -> Self {
        Self::with_dynamic_defaults(
            Value::Str(theme_default.to_owned()),
            Value::Bool(noindex_default),
        )
    }

    pub fn with_dynamic_defaults(theme_default: Value, noindex_default: Value) -> Self {
        let mut definitions: Vec<Definition> = SPECS
            .iter()
            .map(|spec| {
                let key = match spec.namespace {
                    Some(namespace) => format!("{namespace}.{}", spec.name),
                    None => spec.name.to_owned(),
                };

                let default = match spec.default {
                    Bool(value) => Value::Bool(value),
                    Str(value) => Value::Str(value.to_owned()),
                    Nil => Value::Absent,
                    DynamicTheme => theme_default.clone(),
                    DynamicNoindex => noindex_default.clone(),
                };

                let value_type = match default {
                    Value::Bool(_) => Type::Boolean,
                    _ => Type::String,
                };

                Definition {
                    lookup: key.clone(),
                    key,
                    namespace: spec.namespace.map(str::to_owned),
                    default,
                    value_type,
                    allowed: spec
                        .allowed
                        .map(|list| list.iter().map(|s| (*s).to_owned()).collect()),
                    inverted: false,
                }
            })
            .collect();

        let (alias, original) = INVERSE_ALIAS;
        let mut aliased = definitions
            .iter()
            .find(|definition| definition.key == original)
            .expect("the inverse alias names a declared setting")
            .clone();
        aliased.lookup = alias.to_owned();
        aliased.inverted = true;

        let position = definitions
            .iter()
            .position(|definition| definition.key == INVERSE_ALIAS_FOLLOWS)
            .expect("the alias's predecessor is a declared setting")
            + 1;
        definitions.insert(position, aliased);

        Self {
            definitions,
            hash: IndexMap::new(),
        }
    }

    pub fn with_hash<I>(mut self, hash: I) -> Self
    where
        I: IntoIterator<Item = (String, Value)>,
    {
        self.hash = hash.into_iter().collect();
        self
    }

    pub async fn load_for_user(pool: &PgPool, user_id: i64) -> Result<Self, PersistenceError> {
        let serialized: Option<String> =
            sqlx::query_scalar("SELECT settings FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_optional(pool)
                .await?
                .ok_or(PersistenceError::UserNotFound(user_id))?;
        Self::load_serialized(pool, serialized.as_deref()).await
    }

    pub async fn load_for_account(
        pool: &PgPool,
        account_id: i64,
    ) -> Result<Option<Self>, PersistenceError> {
        let serialized: Option<Option<String>> =
            sqlx::query_scalar("SELECT settings FROM users WHERE account_id = $1")
                .bind(account_id)
                .fetch_optional(pool)
                .await?;
        match serialized {
            Some(serialized) => Ok(Some(
                Self::load_serialized(pool, serialized.as_deref()).await?,
            )),
            None => Ok(None),
        }
    }

    async fn load_serialized(
        pool: &PgPool,
        serialized: Option<&str>,
    ) -> Result<Self, PersistenceError> {
        let globals: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT var, value FROM settings WHERE var IN ('theme', 'noindex')")
                .fetch_all(pool)
                .await?;

        let global = |key: &str, fallback: Value| -> Result<Value, PersistenceError> {
            match globals.iter().find(|(var, _)| var == key) {
                Some((_, Some(raw))) if !raw.trim().is_empty() => decode_global(key, raw),
                _ => Ok(fallback),
            }
        };

        let theme = global("theme", Value::Str("default".to_owned()))?;
        let noindex = global("noindex", Value::Bool(false))?;
        let hash = decode_user_hash(serialized)?;

        Ok(Self::with_dynamic_defaults(theme, noindex).with_hash(hash))
    }

    /// Writes the settings, then runs `User#reload_home_feed` (`after_commit, if:
    /// :saved_change_to_settings`): a change queues `MultiMergeIntoOwnHomeWorker` with the
    /// previous `display_own_posts` and `display_own_boosts`.
    pub async fn save_for_user(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        user_id: i64,
    ) -> Result<(), PersistenceError> {
        let mut object = serde_json::Map::new();
        for (key, value) in &self.hash {
            object.insert(key.clone(), json_value(value));
        }
        let serialized = serde_json::to_string(&object)?;

        let previous: Option<(i64, Option<String>)> = sqlx::query_as(
            "WITH old AS (SELECT id, account_id, settings FROM users WHERE id = $2 FOR UPDATE) \
             UPDATE users SET settings = $1, updated_at = CURRENT_TIMESTAMP FROM old \
             WHERE users.id = old.id RETURNING old.account_id, old.settings",
        )
        .bind(serialized)
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
        let Some((account_id, previous)) = previous else {
            return Err(PersistenceError::UserNotFound(user_id));
        };

        let previous = Self::load_serialized(pool, previous.as_deref()).await?;
        if previous.hash != self.hash {
            let old = |key: &str| {
                previous
                    .get(key)
                    .map(|value| json_value(&value))
                    .unwrap_or(serde_json::Value::Null)
            };
            crate::app::workers::perform_async(
                redis,
                crate::app::workers::multi_merge_into_own_home(),
                vec![
                    serde_json::Value::from(account_id),
                    old("display_own_posts"),
                    old("display_own_boosts"),
                ],
            )
            .await?;
        }
        Ok(())
    }

    pub fn keys(&self) -> Vec<&str> {
        self.definitions
            .iter()
            .map(|definition| definition.lookup.as_str())
            .collect()
    }

    pub fn definition_for(&self, key: &str) -> Option<&Definition> {
        self.definitions
            .iter()
            .find(|definition| definition.lookup == key)
    }

    pub fn to_model(&self) -> &Self {
        self
    }

    pub fn to_key(&self) -> &'static str {
        ""
    }

    pub fn persisted(&self) -> bool {
        false
    }

    pub fn type_for_attribute(&self, key: &str) -> Option<Type> {
        self.definition_for(key)
            .map(|definition| definition.value_type)
    }

    pub fn has_attribute(&self, key: &str) -> bool {
        self.definition_for(key).is_some()
    }

    pub fn get(&self, key: &str) -> Result<Value, Error> {
        let definition = self
            .definition_for(key)
            .ok_or_else(|| Error::UnknownKey(key.to_owned()))?;

        let stored = self.hash.get(&definition.key);

        Ok(value_for(definition, stored.cloned()))
    }

    pub fn set(&mut self, key: &str, value: Value) -> Result<(), Error> {
        let definition = self
            .definition_for(key)
            .ok_or_else(|| Error::UnknownKey(key.to_owned()))?
            .clone();

        let cast = type_cast(definition.value_type, &value);

        if let Some(allowed) = &definition.allowed {
            if !allowed.is_empty() {
                let rendered = match &cast {
                    Value::Str(text) => text.clone(),
                    Value::Bool(flag) => flag.to_string(),
                    Value::Absent => String::new(),
                };

                if !allowed.contains(&rendered) {
                    return Err(Error::InvalidValue {
                        key: definition.key.clone(),
                        value: rendered,
                    });
                }
            }
        }

        if matches!(cast, Value::Absent) {
            self.hash.shift_remove(&definition.key);
        } else {
            self.hash
                .insert(definition.key.clone(), value_for(&definition, Some(cast)));
        }

        Ok(())
    }

    pub fn update(&mut self, params: &[(String, Value)]) -> Result<(), Error> {
        for (key, value) in params {
            if matches!(value, Value::Absent) {
                continue;
            }

            self.set(key, value.clone())?;
        }

        Ok(())
    }

    pub fn as_json(&self) -> &IndexMap<String, Value> {
        &self.hash
    }
}

fn decode_global(key: &str, raw: &str) -> Result<Value, PersistenceError> {
    let value: serde_yaml::Value =
        serde_yaml::from_str(raw).map_err(|source| PersistenceError::GlobalYaml {
            key: key.to_owned(),
            source,
        })?;

    match value {
        serde_yaml::Value::Null => Ok(Value::Absent),
        serde_yaml::Value::Bool(value) => Ok(Value::Bool(value)),
        serde_yaml::Value::String(value) => Ok(Value::Str(value)),
        _ => Err(PersistenceError::GlobalValue {
            key: key.to_owned(),
        }),
    }
}

fn decode_user_hash(serialized: Option<&str>) -> Result<IndexMap<String, Value>, PersistenceError> {
    let Some(serialized) = serialized.filter(|value| !value.trim().is_empty()) else {
        return Ok(IndexMap::new());
    };
    let serde_json::Value::Object(object) = serde_json::from_str(serialized)? else {
        return Err(PersistenceError::UserJsonShape);
    };

    object
        .into_iter()
        .map(|(key, value)| {
            let decoded = match value {
                serde_json::Value::Null => Value::Absent,
                serde_json::Value::Bool(value) => Value::Bool(value),
                serde_json::Value::String(value) => Value::Str(value),
                value => return Err(PersistenceError::UserValue { key, value }),
            };
            Ok((key, decoded))
        })
        .collect()
}

fn value_for(definition: &Definition, original: Option<Value>) -> Value {
    let value = match original {
        Some(Value::Absent) | None => definition.default.clone(),
        Some(value) => value,
    };

    if definition.inverted {
        match value {
            Value::Bool(flag) => Value::Bool(!flag),
            Value::Str(_) => Value::Bool(false),
            Value::Absent => Value::Bool(true),
        }
    } else {
        value
    }
}

fn cast_boolean(value: &Value) -> Value {
    const FALSE_VALUES: [&str; 8] = ["0", "f", "F", "false", "FALSE", "off", "OFF", ""];

    match value {
        Value::Bool(flag) => Value::Bool(*flag),
        Value::Absent => Value::Absent,
        Value::Str(text) => {
            if text.is_empty() {
                Value::Absent
            } else {
                Value::Bool(!FALSE_VALUES.contains(&text.as_str()))
            }
        }
    }
}

fn cast_string(value: &Value) -> Value {
    match value {
        Value::Str(text) => Value::Str(text.clone()),
        Value::Bool(true) => Value::Str("t".to_owned()),
        Value::Bool(false) => Value::Str("f".to_owned()),
        Value::Absent => Value::Absent,
    }
}

fn type_cast(value_type: Type, value: &Value) -> Value {
    match value_type {
        Type::Boolean => cast_boolean(value),
        Type::String => cast_string(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> UserSettings {
        UserSettings::new("default", false)
    }

    #[test]
    fn the_type_follows_the_default() {
        let subject = settings();

        assert_eq!(
            subject
                .definition_for("always_send_emails")
                .unwrap()
                .value_type,
            Type::Boolean
        );
        assert_eq!(
            subject
                .definition_for("default_language")
                .unwrap()
                .value_type,
            Type::String
        );
        assert_eq!(
            subject.definition_for("theme").unwrap().value_type,
            Type::String
        );
    }

    #[test]
    fn active_model_glue_exposes_keys_types_and_non_persistence() {
        let subject = settings();
        assert!(std::ptr::eq(subject.to_model(), &subject));
        assert_eq!(subject.to_key(), "");
        assert!(!subject.persisted());
        assert_eq!(
            subject.type_for_attribute("web.trends"),
            Some(Type::Boolean)
        );
        assert_eq!(subject.type_for_attribute("missing"), None);
        assert!(subject.has_attribute("web.trends"));
        assert!(!subject.has_attribute("missing"));
    }

    #[test]
    fn namespaced_keys_are_dotted() {
        let subject = settings();

        assert_eq!(
            subject.definition_for("web.trends").unwrap().key,
            "web.trends"
        );
        assert_eq!(
            subject
                .definition_for("web.trends")
                .unwrap()
                .namespace
                .as_deref(),
            Some("web")
        );
    }

    #[test]
    fn an_unknown_key_is_an_error_both_ways() {
        let mut subject = settings();

        assert_eq!(subject.get("nope"), Err(Error::UnknownKey("nope".into())));
        assert_eq!(
            subject.set("nope", Value::Bool(true)),
            Err(Error::UnknownKey("nope".into()))
        );
    }

    #[test]
    fn the_inverse_alias_negates() {
        let mut subject = settings();

        assert_eq!(subject.get("noindex").unwrap(), Value::Bool(false));
        assert_eq!(subject.get("indexable").unwrap(), Value::Bool(true));

        subject.set("indexable", Value::Bool(true)).unwrap();
        assert_eq!(
            subject.as_json().get("noindex"),
            Some(&Value::Bool(false)),
            "writing indexable stores the negation under noindex"
        );
        assert_eq!(subject.get("indexable").unwrap(), Value::Bool(true));
        assert_eq!(subject.get("noindex").unwrap(), Value::Bool(false));
    }

    #[test]
    fn a_blank_boolean_reverts_to_the_default() {
        let mut subject = settings();

        subject
            .set("aggregate_reblogs", Value::Bool(false))
            .unwrap();
        assert_eq!(subject.as_json().len(), 1);

        subject
            .set("aggregate_reblogs", Value::Str(String::new()))
            .unwrap();
        assert!(subject.as_json().is_empty());
        assert_eq!(subject.get("aggregate_reblogs").unwrap(), Value::Bool(true));
    }

    #[test]
    fn the_allow_list_is_checked_after_casting() {
        let mut subject = settings();

        assert!(subject
            .set("default_privacy", Value::Str("private".into()))
            .is_ok());
        assert_eq!(
            subject.set("default_privacy", Value::Str("bogus".into())),
            Err(Error::InvalidValue {
                key: "default_privacy".into(),
                value: "bogus".into()
            })
        );
        assert!(subject.set("default_privacy", Value::Bool(true)).is_err());
    }

    #[test]
    fn a_boolean_written_to_a_string_setting_becomes_t_or_f() {
        let mut subject = settings();

        subject.set("theme", Value::Bool(true)).unwrap();
        assert_eq!(subject.get("theme").unwrap(), Value::Str("t".into()));

        subject.set("theme", Value::Bool(false)).unwrap();
        assert_eq!(subject.get("theme").unwrap(), Value::Str("f".into()));
    }

    #[test]
    fn update_skips_nils_only() {
        let mut subject = settings();

        subject
            .update(&[
                ("always_send_emails".into(), Value::Bool(true)),
                ("aggregate_reblogs".into(), Value::Absent),
            ])
            .unwrap();

        assert_eq!(subject.as_json().len(), 1);
        assert_eq!(
            subject.as_json().get("always_send_emails"),
            Some(&Value::Bool(true))
        );
    }

    #[test]
    fn the_dynamic_defaults_come_from_the_seam() {
        let subject = UserSettings::new("mastodon-light", true);

        assert_eq!(
            subject.get("theme").unwrap(),
            Value::Str("mastodon-light".into())
        );
        assert_eq!(subject.get("noindex").unwrap(), Value::Bool(true));
        assert_eq!(subject.get("indexable").unwrap(), Value::Bool(false));
    }

    #[test]
    fn runtime_default_types_follow_the_runtime_values() {
        let subject =
            UserSettings::with_dynamic_defaults(Value::Bool(true), Value::Str("off".into()));

        assert_eq!(
            subject.definition_for("theme").unwrap().value_type,
            Type::Boolean
        );
        assert_eq!(
            subject.definition_for("noindex").unwrap().value_type,
            Type::String
        );
        assert_eq!(subject.get("theme").unwrap(), Value::Bool(true));
        assert_eq!(subject.get("noindex").unwrap(), Value::Str("off".into()));
    }

    #[test]
    fn the_backing_hash_preserves_json_insertion_order() {
        let hash = decode_user_hash(Some(
            r#"{"web.trends":false,"theme":"contrast","noindex":true}"#,
        ))
        .unwrap();
        let subject = settings().with_hash(hash);

        assert_eq!(
            subject
                .as_json()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["web.trends", "theme", "noindex"]
        );
    }
}
