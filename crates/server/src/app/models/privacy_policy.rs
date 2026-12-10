use chrono::{NaiveDate, NaiveDateTime};
use sqlx::PgPool;

use crate::error::AppResult;

pub const SETTING_VAR: &str = "site_terms";
pub const DEFAULT_PRIVACY_POLICY: &str =
    include_str!("../../../../../config/templates/privacy-policy.md");

pub fn default_updated_at() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2022, 10, 7)
        .expect("2022-10-07 is a date")
        .and_hms_opt(0, 0, 0)
        .expect("midnight is a time")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyPolicy {
    pub updated_at: Option<NaiveDateTime>,
    pub text: Option<String>,
}

pub async fn current(pool: &PgPool, default_policy: &str) -> AppResult<PrivacyPolicy> {
    let setting = crate::models::setting::find_by_var(pool, SETTING_VAR).await?;
    let custom = match &setting {
        Some(setting) => setting
            .value()?
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned),
        None => None,
    };

    Ok(match custom {
        Some(text) => PrivacyPolicy {
            text: Some(text),
            updated_at: setting.and_then(|setting| setting.updated_at),
        },
        None => PrivacyPolicy {
            text: Some(default_policy.to_owned()),
            updated_at: Some(default_updated_at()),
        },
    })
}
