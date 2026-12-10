use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_json::Value;

use crate::app::lib::admin::metrics::{ParamValue, Params, Window};
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::{self, Parameters};
use crate::vendor::ruby_date;
use crate::AppState;

pub fn metrics_params(params: &Parameters) -> Params {
    let mut converted = Params::new();
    for (key, value) in &params.value {
        if let Some(entry) = param_value(value) {
            converted.insert(key.clone(), entry);
        }
    }
    converted
}

fn param_value(value: &Value) -> Option<ParamValue> {
    match value {
        Value::Null => None,
        Value::Bool(flag) => Some(ParamValue::Bool(*flag)),
        Value::Object(map) => {
            let mut nested = Params::new();
            for (key, entry) in map {
                if let Some(entry) = param_value(entry) {
                    nested.insert(key.clone(), entry);
                }
            }
            Some(ParamValue::Nested(nested))
        }
        other => action_controller::to_param_string(other).map(ParamValue::Text),
    }
}

pub fn keys(params: &Parameters) -> Vec<String> {
    params.array("keys")
}

fn required(params: &Parameters, key: &str) -> AppResult<String> {
    params
        .string(key)
        .filter(|value| !crate::vendor::ruby_string::is_blank(value))
        .ok_or_else(|| action_controller::parameter_missing(key))
}

pub fn datetime_window(params: &Parameters) -> AppResult<Window> {
    let start_at = parse_datetime(&required(params, "start_at")?)?;
    let end_at = parse_datetime(&required(params, "end_at")?)?;
    Ok(Window::new(start_at, end_at))
}

pub fn optional_datetime_window(params: &Parameters) -> AppResult<Option<Window>> {
    let start_at = params.string("start_at");
    let end_at = params.string("end_at");
    if start_at
        .as_deref()
        .is_none_or(crate::vendor::ruby_string::is_blank)
        || end_at
            .as_deref()
            .is_none_or(crate::vendor::ruby_string::is_blank)
    {
        return Ok(None);
    }
    Ok(Some(Window::new(
        parse_datetime(start_at.as_deref().unwrap_or_default())?,
        parse_datetime(end_at.as_deref().unwrap_or_default())?,
    )))
}

pub fn date_bounds(params: &Parameters) -> AppResult<(NaiveDate, NaiveDate)> {
    let start_at = parse_date(&required(params, "start_at")?)?;
    let end_at = parse_date(&required(params, "end_at")?)?;
    Ok((start_at, end_at))
}

fn parse_datetime(value: &str) -> AppResult<DateTime<FixedOffset>> {
    ruby_date::to_datetime(value)
        .map_err(|_| AppError::InvalidDate)?
        .ok_or(AppError::InvalidDate)
}

fn parse_date(value: &str) -> AppResult<NaiveDate> {
    ruby_date::to_date(value)
        .map_err(|_| AppError::InvalidDate)?
        .ok_or(AppError::InvalidDate)
}

pub fn authorize_scope(user: &crate::auth::OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read"])?;
    Ok(())
}

pub async fn authorize_dashboard(
    state: &AppState,
    user: &crate::auth::OptionalCurrentUser,
) -> AppResult<()> {
    let pundit =
        crate::app::controllers::api::v1::admin::trends::base_controller::pundit(state, user)
            .await?;
    pundit.authorize(crate::policies::dashboard::index)
}
