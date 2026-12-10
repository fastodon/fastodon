//! `Settings::Preferences::PostingDefaultsController`: the posting-defaults page edits
//! `default_privacy` as a public/private choice plus a "discoverable" flag.

use serde_json::Value;

use super::base_controller::{self, UserParams};
use crate::error::AppError;
use crate::models::user_settings::{UserSettings, Value as SettingValue};
use crate::vendor::action_controller::{to_param_string, Parameters};
use crate::vendor::active_model;

/// `#split_default_privacy`, from `current_user.setting_default_privacy`.
pub fn split_default_privacy(default_privacy: &str) -> &'static str {
    match default_privacy {
        "public" | "unlisted" => "public",
        _ => "private",
    }
}

/// `#split_default_privacy_discoverable?`.
pub fn split_default_privacy_discoverable(default_privacy: &str) -> bool {
    default_privacy == "public"
}

/// `#user_params`: the base params, with `split_default_privacy` and
/// `split_default_privacy_discoverable` also permitted and folded into `default_privacy`.
pub fn user_params(params: &Parameters, settings: &UserSettings) -> Result<UserParams, AppError> {
    let mut fields = base_controller::user_params(params, settings)?;

    // Upstream indexes `params[:settings_attributes]` unconditionally, so a request without a
    // permitted settings hash raises NoMethodError.
    let Some(Value::Object(attributes)) = params.dig(&["user", "settings_attributes"]) else {
        return Err(AppError::Internal(
            "undefined method '[]' for nil".to_owned(),
        ));
    };

    if let Some(split) = attributes
        .get("split_default_privacy")
        .filter(|value| !matches!(value, Value::Null | Value::Bool(false)))
        .and_then(to_param_string)
    {
        let discoverable = attributes
            .get("split_default_privacy_discoverable")
            .is_some_and(active_model::truthy_json);
        let default_privacy = if split == "public" && !discoverable {
            "unlisted".to_owned()
        } else {
            split
        };
        assign(&mut fields, "default_privacy", default_privacy);
    }

    let private = fields.settings.iter().any(|(key, value)| {
        key == "default_privacy" && matches!(value, SettingValue::Str(value) if value == "private")
    });
    if private {
        assign(&mut fields, "default_quote_policy", "nobody".to_owned());
    }

    Ok(fields)
}

/// `params[:settings_attributes][key] = value`: replaces in place, else appends.
fn assign(fields: &mut UserParams, key: &str, value: String) {
    match fields.settings.iter_mut().find(|(name, _)| name == key) {
        Some(slot) => slot.1 = SettingValue::Str(value),
        None => fields
            .settings
            .push((key.to_owned(), SettingValue::Str(value))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params_of(user: Value) -> Parameters {
        let Value::Object(value) = serde_json::json!({ "user": user }) else {
            unreachable!()
        };
        Parameters {
            value,
            ..Parameters::default()
        }
    }

    fn params(attributes: Value) -> Parameters {
        params_of(serde_json::json!({ "settings_attributes": attributes }))
    }

    fn settings_of(attributes: Value) -> Vec<(String, SettingValue)> {
        user_params(&params(attributes), &UserSettings::new("default", false))
            .unwrap()
            .settings
    }

    fn get<'a>(settings: &'a [(String, SettingValue)], key: &str) -> Option<&'a SettingValue> {
        settings
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    fn string(value: &str) -> SettingValue {
        SettingValue::Str(value.to_owned())
    }

    #[test]
    fn the_split_choice_maps_onto_default_privacy() {
        let discoverable = settings_of(serde_json::json!({
            "split_default_privacy": "public",
            "split_default_privacy_discoverable": "1",
        }));
        assert_eq!(
            get(&discoverable, "default_privacy"),
            Some(&string("public"))
        );
        assert_eq!(get(&discoverable, "split_default_privacy"), None);

        let quiet = settings_of(serde_json::json!({
            "split_default_privacy": "public",
            "split_default_privacy_discoverable": "0",
        }));
        assert_eq!(get(&quiet, "default_privacy"), Some(&string("unlisted")));

        let unchecked = settings_of(serde_json::json!({ "split_default_privacy": "public" }));
        assert_eq!(
            get(&unchecked, "default_privacy"),
            Some(&string("unlisted"))
        );

        let private = settings_of(serde_json::json!({
            "split_default_privacy": "private",
            "default_quote_policy": "public",
        }));
        assert_eq!(get(&private, "default_privacy"), Some(&string("private")));
        assert_eq!(
            get(&private, "default_quote_policy"),
            Some(&string("nobody"))
        );
    }

    #[test]
    fn without_the_split_choice_default_privacy_is_taken_as_given() {
        let given = settings_of(serde_json::json!({ "default_privacy": "unlisted" }));
        assert_eq!(get(&given, "default_privacy"), Some(&string("unlisted")));
        assert_eq!(get(&given, "default_quote_policy"), None);

        let private = settings_of(serde_json::json!({ "default_privacy": "private" }));
        assert_eq!(
            get(&private, "default_quote_policy"),
            Some(&string("nobody"))
        );
    }

    #[test]
    fn a_missing_settings_hash_raises_as_upstream() {
        let params = params_of(serde_json::json!({ "locale": "en" }));
        assert!(user_params(&params, &UserSettings::new("default", false)).is_err());
    }

    #[test]
    fn the_split_helpers_follow_the_stored_privacy() {
        assert_eq!(split_default_privacy("public"), "public");
        assert_eq!(split_default_privacy("unlisted"), "public");
        assert_eq!(split_default_privacy("private"), "private");
        assert_eq!(split_default_privacy("direct"), "private");
        assert!(split_default_privacy_discoverable("public"));
        assert!(!split_default_privacy_discoverable("unlisted"));
    }
}
