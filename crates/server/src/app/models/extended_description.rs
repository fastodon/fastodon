use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtendedDescription {
    pub updated_at: Option<NaiveDateTime>,
    pub text: Option<String>,
}

pub const SETTING_VAR: &str = "site_extended_description";

pub async fn current(pool: &PgPool) -> AppResult<ExtendedDescription> {
    let Some(setting) = crate::models::setting::find_by_var(pool, SETTING_VAR).await? else {
        return Ok(ExtendedDescription::default());
    };
    let text = setting.value()?;
    let Some(text) = text.as_str().filter(|text| !text.is_empty()) else {
        return Ok(ExtendedDescription::default());
    };
    Ok(ExtendedDescription {
        text: Some(text.to_owned()),
        updated_at: setting.updated_at,
    })
}
