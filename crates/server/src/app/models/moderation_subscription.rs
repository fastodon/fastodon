//! `ModerationSubscription`: a remote moderation list the server follows.

use std::collections::HashMap;

use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

/// `DOMAIN_BLOCK_SEVERITY_TO_ACTION`.
pub fn domain_block_severity_to_action(severity: &str) -> Option<&'static str> {
    match severity {
        "suspend" => Some("reject"),
        "silence" => Some("limit"),
        _ => None,
    }
}

/// `PRIORITY_LIMIT`.
pub const PRIORITY_LIMIT: i64 = (1 << 31) - 1;

/// `enum :type, { csv_list: 0, json: 1 }`.
pub const TYPES: [&str; 2] = ["csv_list", "json"];

/// `enum :list_action, { accept: 0, reject: 1 }, suffix: :action`.
pub const LIST_ACTIONS: [&str; 2] = ["accept", "reject"];

pub const COLUMNS: &str = "id, name, type, url, list_action, priority, override_unattributed, \
                           apply_automatically, retract_automatically, preserve_relationships, \
                           last_synced_at, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ModerationSubscription {
    pub id: i64,
    pub name: Option<String>,
    #[sqlx(rename = "type")]
    pub kind: i32,
    pub url: String,
    pub list_action: Option<i32>,
    pub priority: Option<i32>,
    pub override_unattributed: bool,
    pub apply_automatically: bool,
    pub retract_automatically: bool,
    pub preserve_relationships: bool,
    pub last_synced_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

fn enum_name(names: &[&'static str], value: i32) -> Option<&'static str> {
    usize::try_from(value)
        .ok()
        .and_then(|index| names.get(index).copied())
}

fn enum_value(names: &[&str], name: &str) -> Option<i32> {
    names
        .iter()
        .position(|candidate| *candidate == name)
        .and_then(|index| i32::try_from(index).ok())
}

impl ModerationSubscription {
    /// `type`.
    pub fn type_name(&self) -> Option<&'static str> {
        enum_name(&TYPES, self.kind)
    }

    /// `list_action`.
    pub fn list_action_name(&self) -> Option<&'static str> {
        self.list_action
            .and_then(|value| enum_name(&LIST_ACTIONS, value))
    }

    /// `apply_conditions`.
    pub fn apply_conditions(&self) -> &'static str {
        apply_conditions(self.apply_automatically, self.preserve_relationships)
    }

    /// `to_log_human_identifier`.
    pub fn to_log_human_identifier(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn attributes(&self) -> Attributes {
        Attributes {
            name: self.name.clone(),
            url: Some(self.url.clone()),
            priority: self.priority.map(|priority| priority.to_string()),
            list_action: self.list_action_name().map(str::to_owned),
            apply_automatically: self.apply_automatically,
            preserve_relationships: self.preserve_relationships,
            retract_automatically: Some(self.retract_automatically),
            override_unattributed: self.override_unattributed,
        }
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_subscriptions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    /// `ModerationSubscription.order(priority: :asc)`, or `:desc`.
    pub async fn by_priority(pool: &PgPool, descending: bool) -> AppResult<Vec<Self>> {
        let direction = if descending { "DESC" } else { "ASC" };
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_subscriptions ORDER BY priority {direction}"
        )))
        .fetch_all(pool)
        .await?)
    }

    /// `ModerationSubscription.all`.
    pub async fn all(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_subscriptions"
        )))
        .fetch_all(pool)
        .await?)
    }

    /// `ModerationSubscription.new(params.merge('type' => 'csv_list')).save`.
    pub async fn create(
        pool: &PgPool,
        attributes: &Attributes,
    ) -> AppResult<Result<Self, Vec<Error>>> {
        let errors = attributes.validate();
        if !errors.is_empty() {
            return Ok(Err(errors));
        }
        Ok(Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO moderation_subscriptions \
             (name, type, url, list_action, priority, override_unattributed, apply_automatically, \
              retract_automatically, preserve_relationships, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, (now() AT TIME ZONE 'UTC'), \
                     (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(&attributes.name)
        .bind(enum_value(&TYPES, "csv_list"))
        .bind(&attributes.url)
        .bind(attributes.list_action_value())
        .bind(attributes.priority_value())
        .bind(attributes.override_unattributed)
        .bind(attributes.apply_automatically)
        .bind(attributes.retract_automatically)
        .bind(attributes.preserve_relationships)
        .fetch_one(pool)
        .await?))
    }

    /// `update(resource_params)`; a save without changes leaves the row alone.
    pub async fn update(
        &self,
        pool: &PgPool,
        attributes: &Attributes,
    ) -> AppResult<Result<Self, Vec<Error>>> {
        let errors = attributes.validate();
        if !errors.is_empty() {
            return Ok(Err(errors));
        }
        // Dirty tracking compares the cast values, so `"05"` for a priority of 5 is no change.
        let unchanged = attributes.name == self.name
            && attributes.url.as_deref() == Some(self.url.as_str())
            && attributes.list_action_value() == self.list_action
            && attributes.priority_value() == self.priority
            && attributes.override_unattributed == self.override_unattributed
            && attributes.apply_automatically == self.apply_automatically
            && attributes.retract_automatically == Some(self.retract_automatically)
            && attributes.preserve_relationships == self.preserve_relationships;
        if unchanged {
            return Ok(Ok(self.clone()));
        }
        Ok(Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE moderation_subscriptions SET name = $2, url = $3, list_action = $4, \
             priority = $5, override_unattributed = $6, apply_automatically = $7, \
             retract_automatically = $8, preserve_relationships = $9, \
             updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(&attributes.name)
        .bind(&attributes.url)
        .bind(attributes.list_action_value())
        .bind(attributes.priority_value())
        .bind(attributes.override_unattributed)
        .bind(attributes.apply_automatically)
        .bind(attributes.retract_automatically)
        .bind(attributes.preserve_relationships)
        .fetch_one(pool)
        .await?))
    }

    /// `destroy!`: `has_many :advisories, :suggestions, dependent: :delete_all`.
    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query(
            "DELETE FROM moderation_subscription_advisories WHERE moderation_subscription_id = $1",
        )
        .bind(self.id)
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM moderation_suggestions WHERE moderation_subscription_id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM moderation_subscriptions WHERE id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// `touch(:last_synced_at)`.
    pub async fn touch_last_synced_at(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query(
            "UPDATE moderation_subscriptions SET last_synced_at = (now() AT TIME ZONE 'UTC'), \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(self.id)
        .execute(pool)
        .await?;
        Ok(())
    }
}

/// `apply_conditions` of the two flags.
pub fn apply_conditions(apply_automatically: bool, preserve_relationships: bool) -> &'static str {
    match (apply_automatically, preserve_relationships) {
        (false, _) => "never",
        (true, true) => "safely",
        (true, false) => "always",
    }
}

/// The attributes the admin form assigns, cast as ActiveRecord casts them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attributes {
    pub name: Option<String>,
    pub url: Option<String>,
    /// The submitted priority, before type cast.
    pub priority: Option<String>,
    pub list_action: Option<String>,
    pub apply_automatically: bool,
    pub preserve_relationships: bool,
    /// `nil` when a blank value was submitted; the `NOT NULL` column then refuses the save.
    pub retract_automatically: Option<bool>,
    pub override_unattributed: bool,
}

impl Default for Attributes {
    /// `ModerationSubscription.new`, with the column defaults.
    fn default() -> Self {
        Self {
            name: None,
            url: None,
            priority: None,
            list_action: None,
            apply_automatically: false,
            preserve_relationships: true,
            retract_automatically: Some(true),
            override_unattributed: false,
        }
    }
}

/// A failed validation, in the order `errors` lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    UrlBlank,
    UrlInvalid,
    PriorityBlank,
    PriorityNotANumber,
    PriorityOutOfRange,
}

impl Error {
    pub fn attribute(self) -> &'static str {
        match self {
            Error::NameBlank => "name",
            Error::UrlBlank | Error::UrlInvalid => "url",
            _ => "priority",
        }
    }

    /// The `errors.messages` text.
    pub fn message(self) -> String {
        match self {
            Error::NameBlank | Error::UrlBlank | Error::PriorityBlank => {
                "can't be blank".to_owned()
            }
            Error::UrlInvalid => "is invalid".to_owned(),
            Error::PriorityNotANumber => "is not a number".to_owned(),
            Error::PriorityOutOfRange => format!("must be in -{PRIORITY_LIMIT}..{PRIORITY_LIMIT}"),
        }
    }
}

impl Attributes {
    /// `list_action=`: a name the enum knows, or nil for a blank one; another value raises
    /// `ArgumentError` upstream.
    pub fn assign_list_action(&mut self, value: Option<&str>) -> AppResult<()> {
        self.list_action = match value {
            None => None,
            Some(value) if crate::vendor::ruby_string::is_blank(value) => None,
            Some(value) if LIST_ACTIONS.contains(&value) => Some(value.to_owned()),
            Some(value) => {
                return Err(AppError::Internal(format!(
                    "ArgumentError: '{value}' is not a valid list_action"
                )))
            }
        };
        Ok(())
    }

    /// `apply_conditions=`: an unknown condition raises `ArgumentError`.
    pub fn assign_apply_conditions(&mut self, conditions: &str) -> AppResult<()> {
        match conditions {
            "never" => self.apply_automatically = false,
            "always" => {
                self.apply_automatically = true;
                self.preserve_relationships = false;
            }
            "safely" => {
                self.apply_automatically = true;
                self.preserve_relationships = true;
            }
            _ => return Err(AppError::Internal("ArgumentError".to_owned())),
        }
        Ok(())
    }

    pub fn apply_conditions(&self) -> &'static str {
        apply_conditions(self.apply_automatically, self.preserve_relationships)
    }

    fn list_action_value(&self) -> Option<i32> {
        self.list_action
            .as_deref()
            .and_then(|name| enum_value(&LIST_ACTIONS, name))
    }

    /// The integer the column stores: `ActiveModel::Type::Integer` casts with `to_i`.
    fn priority_value(&self) -> Option<i32> {
        self.priority
            .as_deref()
            .filter(|value| !crate::vendor::ruby_string::is_blank(value))
            .and_then(|value| i32::try_from(crate::vendor::ruby_coerce::to_i(value)).ok())
    }

    /// `validates :name, presence: true`, `validates :url, presence: true, url: true` and
    /// `validates :priority, presence: true, numericality: { in: -LIMIT..LIMIT }`.
    pub fn validate(&self) -> Vec<Error> {
        let blank = |value: &Option<String>| {
            value
                .as_deref()
                .is_none_or(crate::vendor::ruby_string::is_blank)
        };
        let mut errors = Vec::new();
        if blank(&self.name) {
            errors.push(Error::NameBlank);
        }
        if blank(&self.url) {
            errors.push(Error::UrlBlank);
        }
        if !crate::validators::url::is_compliant(self.url.as_deref().unwrap_or_default()) {
            errors.push(Error::UrlInvalid);
        }
        let priority = self.priority.as_deref().map(str::trim);
        if priority.is_none_or(str::is_empty) {
            errors.push(Error::PriorityBlank);
        }
        match priority.and_then(parse_number) {
            None => errors.push(Error::PriorityNotANumber),
            Some(number)
                if (-(PRIORITY_LIMIT as f64)..=PRIORITY_LIMIT as f64).contains(&number) => {}
            Some(_) => errors.push(Error::PriorityOutOfRange),
        }
        errors
    }
}

/// `NumericalityValidator#parse_as_number` of a submitted string: an integer, or what
/// `Kernel.Float` accepts that is not a hexadecimal literal.
fn parse_number(value: &str) -> Option<f64> {
    static FLOAT: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let float = FLOAT.get_or_init(|| {
        regex::Regex::new(
            r"\A[ \t\n\x0B\x0C\r]*[+-]?(?:\d+(?:_\d+)*(?:\.(?:\d+(?:_\d+)*)?)?|\.\d+(?:_\d+)*)(?:[eE][+-]?\d+(?:_\d+)*)?[ \t\n\x0B\x0C\r]*\z",
        )
        .expect("valid regex")
    });
    let unsigned = value.strip_prefix(['+', '-']).unwrap_or(value);
    if unsigned.starts_with("0x") || unsigned.starts_with("0X") || !float.is_match(value) {
        return None;
    }
    value.trim().replace('_', "").parse::<f64>().ok()
}

/// The `name` of each of the subscriptions `ids` that still exists.
pub async fn names(pool: &PgPool, ids: &[i64]) -> AppResult<HashMap<i64, Option<String>>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id, name FROM moderation_subscriptions WHERE id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attributes(name: &str, url: &str, priority: &str) -> Attributes {
        Attributes {
            name: Some(name.to_owned()),
            url: Some(url.to_owned()),
            priority: Some(priority.to_owned()),
            ..Attributes::default()
        }
    }

    #[test]
    fn the_validations_follow_the_upstream_declarations() {
        assert!(attributes("List", "https://example.com/list.csv", "10")
            .validate()
            .is_empty());
        assert_eq!(
            attributes("", "", "").validate(),
            [
                Error::NameBlank,
                Error::UrlBlank,
                Error::UrlInvalid,
                Error::PriorityBlank,
                Error::PriorityNotANumber
            ]
        );
        assert_eq!(
            attributes("List", "ftp://example.com", "abc").validate(),
            [Error::UrlInvalid, Error::PriorityNotANumber]
        );
        assert_eq!(
            attributes("List", "https://example.com", "2147483648").validate(),
            [Error::PriorityOutOfRange]
        );
        assert!(attributes("List", "https://example.com", "-2147483647")
            .validate()
            .is_empty());
        assert_eq!(
            attributes("List", "https://example.com", "0x1A").validate(),
            [Error::PriorityNotANumber]
        );
    }

    #[test]
    fn numbers_parse_as_kernel_float_does() {
        assert_eq!(parse_number(".5"), Some(0.5));
        assert_eq!(parse_number("5."), Some(5.0));
        assert_eq!(parse_number("1_000"), Some(1000.0));
        assert_eq!(parse_number(" 10 "), Some(10.0));
        assert_eq!(parse_number("1E+3"), Some(1000.0));
        for invalid in ["1__0", "Infinity", "NaN", "1.5e", "10a", ".", ""] {
            assert_eq!(parse_number(invalid), None, "{invalid}");
        }
        let stored = Attributes {
            priority: Some("1e3".to_owned()),
            ..Attributes::default()
        };
        assert_eq!(stored.priority_value(), Some(1));
    }

    #[test]
    fn apply_conditions_round_trip_through_the_flags() {
        let mut attributes = Attributes::default();
        assert_eq!(attributes.apply_conditions(), "never");
        attributes.assign_apply_conditions("always").unwrap();
        assert_eq!(attributes.apply_conditions(), "always");
        attributes.assign_apply_conditions("safely").unwrap();
        assert_eq!(attributes.apply_conditions(), "safely");
        attributes.assign_apply_conditions("never").unwrap();
        assert!(!attributes.apply_automatically);
        assert!(attributes.preserve_relationships);
        assert!(attributes.assign_apply_conditions("sometimes").is_err());
    }

    #[test]
    fn domain_block_severities_map_to_actions() {
        assert_eq!(domain_block_severity_to_action("suspend"), Some("reject"));
        assert_eq!(domain_block_severity_to_action("silence"), Some("limit"));
        assert_eq!(domain_block_severity_to_action("noop"), None);
    }
}
