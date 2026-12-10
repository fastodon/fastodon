use serde_json::Value;

use crate::app::controllers::application_controller::Web;
use crate::error::{AppError, AppResult};
use crate::models::user_settings::{Type, UserSettings, Value as SettingValue};
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub struct UserParams {
    pub locale: Option<Option<String>>,
    pub time_zone: Option<Option<String>>,
    pub chosen_languages: Option<Option<Vec<String>>>,
    pub settings: Vec<(String, SettingValue)>,
}

pub fn user_params(params: &Parameters, settings: &UserSettings) -> Result<UserParams, AppError> {
    params.require("user")?;

    let scalar = |name: &str| {
        params
            .dig(&["user", name])
            .map(action_controller::to_param_string)
    };

    let chosen_languages = params
        .dig(&["user", "chosen_languages"])
        .map(|value| match value {
            Value::Array(items) => items
                .iter()
                .map(action_controller::to_param_string)
                .collect(),
            other => vec![action_controller::to_param_string(other)],
        })
        .map(crate::models::user::normalize_chosen_languages);

    let mut attributes = Vec::new();
    if let Some(Value::Object(map)) = params.dig(&["user", "settings_attributes"]) {
        for key in settings.keys() {
            if let Some(value) = map.get(key) {
                if let Some(value) = setting_value(settings, key, value) {
                    attributes.push((key.to_owned(), value));
                }
            }
        }
    }

    Ok(UserParams {
        locale: scalar("locale"),
        time_zone: scalar("time_zone"),
        chosen_languages,
        settings: attributes,
    })
}

fn setting_value(settings: &UserSettings, key: &str, value: &Value) -> Option<SettingValue> {
    let raw = action_controller::to_param_string(value)?;
    match settings.type_for_attribute(key) {
        Some(Type::Boolean) => Some(SettingValue::Bool(crate::vendor::active_model::truthy(
            Some(raw.as_str()),
        ))),
        _ => Some(SettingValue::Str(raw)),
    }
}

pub async fn update(
    state: &AppState,
    web: &mut Web,
    fields: &UserParams,
) -> AppResult<Result<String, Vec<String>>> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;

    let mut settings = UserSettings::load_for_user(state.reading(), current.user.id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    if let Err(error) = settings.update(&fields.settings) {
        return Ok(Err(vec![message_for(&error)]));
    }

    let locale = fields
        .locale
        .as_ref()
        .map(|value| crate::models::user::normalize_locale(value.as_deref()));
    let time_zone = fields
        .time_zone
        .as_ref()
        .map(|value| crate::models::user::normalize_time_zone(value.as_deref()));

    let mut assignments = Vec::new();
    if locale.is_some() {
        assignments.push("locale");
    }
    if time_zone.is_some() {
        assignments.push("time_zone");
    }
    if fields.chosen_languages.is_some() {
        assignments.push("chosen_languages");
    }
    if !assignments.is_empty() {
        let columns: Vec<String> = assignments
            .iter()
            .enumerate()
            .map(|(index, column)| format!("{column} = ${}", index + 1))
            .collect();
        let statement = format!(
            "UPDATE users SET {} WHERE id = ${}",
            columns.join(", "),
            assignments.len() + 1
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(&*statement));
        if let Some(locale) = &locale {
            query = query.bind(locale.clone());
        }
        if let Some(time_zone) = &time_zone {
            query = query.bind(time_zone.clone());
        }
        if let Some(chosen_languages) = &fields.chosen_languages {
            query = query.bind(chosen_languages.clone());
        }
        query.bind(current.user.id).execute(state.writing()).await?;
    }

    settings
        .save_for_user(state.writing(), &mut state.redis.clone(), current.user.id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

    let effective = match locale {
        Some(Some(locale)) => locale,
        Some(None) => crate::config::i18n::default_locale(&state.env).to_owned(),
        None => sqlx::query_scalar::<_, Option<String>>("SELECT locale FROM users WHERE id = $1")
            .bind(current.user.id)
            .fetch_one(state.reading())
            .await?
            .unwrap_or_else(|| crate::config::i18n::default_locale(&state.env).to_owned()),
    };

    Ok(Ok(effective))
}

fn message_for(error: &crate::models::user_settings::Error) -> String {
    use crate::models::user_settings::Error;
    match error {
        Error::UnknownKey(key) => format!("Undefined setting: {key}"),
        Error::InvalidValue { key, value } => format!("Invalid value for setting {key}: {value}"),
    }
}
