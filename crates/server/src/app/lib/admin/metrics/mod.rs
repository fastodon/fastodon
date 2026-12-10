pub mod dimension;
pub mod measure;
pub mod retention;

use std::collections::BTreeMap;

use chrono::{DateTime, Days, FixedOffset, NaiveDate};

pub const CACHE_TTL_SECONDS: i64 = 300;

#[derive(Debug, Clone, PartialEq)]
pub enum ParamValue {
    Bool(bool),
    Text(String),
    Nested(Params),
}

impl ParamValue {
    pub fn to_param_string(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Text(value) => value.clone(),
            Self::Nested(params) => params.canonicalized(),
        }
    }

    pub fn is_truthy(&self) -> bool {
        !matches!(self, Self::Bool(false))
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    pub fn is_blank(&self) -> bool {
        match self {
            Self::Bool(_) => false,
            Self::Text(value) => value.is_empty(),
            Self::Nested(params) => params.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params {
    entries: BTreeMap<String, ParamValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("param is missing or the value is empty: {0}")]
pub struct ParameterMissing(pub String);

impl Params {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn insert(&mut self, key: impl Into<String>, value: ParamValue) -> &mut Self {
        self.entries.insert(key.into(), value);
        self
    }

    pub fn with(mut self, key: impl Into<String>, value: ParamValue) -> Self {
        self.insert(key, value);
        self
    }

    pub fn with_text(self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.with(key, ParamValue::Text(value.into()))
    }

    pub fn get(&self, key: &str) -> Option<&ParamValue> {
        self.entries.get(key)
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(ParamValue::as_text)
    }

    pub fn truthy(&self, key: &str) -> bool {
        self.get(key).is_some_and(ParamValue::is_truthy)
    }

    pub fn require(&self, key: &str) -> Result<Params, ParameterMissing> {
        match self.get(key) {
            Some(ParamValue::Nested(params)) if !params.is_empty() => Ok(params.clone()),
            Some(value) if !value.is_blank() => {
                Err(ParameterMissing(format!("{key} is not a parameter hash")))
            }
            _ => Err(ParameterMissing(key.to_owned())),
        }
    }

    pub fn permit(&self, keys: &[&str]) -> Params {
        let mut permitted = Params::new();
        for key in keys {
            if let Some(value) = self.get(key) {
                permitted.insert(*key, value.clone());
            }
        }
        permitted
    }

    pub fn canonicalized(&self) -> String {
        self.entries
            .iter()
            .map(|(key, value)| format!("{key}={}", value.to_param_string()))
            .collect::<Vec<_>>()
            .join(";")
    }
}

pub fn dates_between(period: (NaiveDate, NaiveDate)) -> Vec<NaiveDate> {
    let (first, last) = period;
    let mut dates = Vec::new();
    let mut date = first;
    while date <= last {
        dates.push(date);
        let Some(next) = date.succ_opt() else { break };
        date = next;
    }
    dates
}

pub fn datetime_to_s(value: &DateTime<FixedOffset>) -> String {
    value.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start_at: DateTime<FixedOffset>,
    pub end_at: DateTime<FixedOffset>,
}

impl Window {
    pub fn new(start_at: DateTime<FixedOffset>, end_at: DateTime<FixedOffset>) -> Self {
        Self { start_at, end_at }
    }

    pub fn bounded_to_two_years(self) -> Self {
        let earliest = self
            .end_at
            .checked_sub_months(chrono::Months::new(24))
            .unwrap_or(DateTime::<FixedOffset>::MIN_UTC.with_timezone(self.end_at.offset()));
        Self {
            start_at: self.start_at.max(earliest),
            end_at: self.end_at,
        }
    }

    pub fn start_date(&self) -> NaiveDate {
        self.start_at.date_naive()
    }

    pub fn end_date(&self) -> NaiveDate {
        self.end_at.date_naive()
    }

    pub fn length_of_period(&self) -> i64 {
        (self.end_date() - self.start_date()).num_days()
    }

    pub fn time_period(&self) -> (NaiveDate, NaiveDate) {
        (self.start_date(), self.end_date())
    }

    pub fn previous_time_period(&self) -> (NaiveDate, NaiveDate) {
        let length = chrono::Duration::days(self.length_of_period() + 1);
        (self.start_date() - length, self.end_date() - length)
    }

    pub fn previous_window(&self) -> Self {
        let length = chrono::Duration::days(self.length_of_period());
        Self {
            start_at: self.start_at - length,
            end_at: self.end_at - length,
        }
    }

    pub fn dates(&self) -> Vec<NaiveDate> {
        dates_between(self.time_period())
    }

    pub fn previous_dates(&self) -> Vec<NaiveDate> {
        dates_between(self.previous_time_period())
    }

    pub fn beginning_of_day(&self) -> DateTime<FixedOffset> {
        self.start_at
            .timezone()
            .from_local_datetime(
                &self
                    .start_date()
                    .and_hms_opt(0, 0, 0)
                    .expect("midnight is valid"),
            )
            .single()
            .unwrap_or(self.start_at)
    }

    fn end_day_boundary(&self) -> DateTime<FixedOffset> {
        let next = self
            .end_date()
            .checked_add_days(Days::new(1))
            .unwrap_or(self.end_date());
        self.end_at
            .timezone()
            .from_local_datetime(&next.and_hms_opt(0, 0, 0).expect("midnight is valid"))
            .single()
            .unwrap_or(self.end_at)
    }

    pub fn earliest_status_id(&self) -> i64 {
        crate::support::snowflake::id_at_seconds(self.beginning_of_day().timestamp())
    }

    pub fn latest_status_id(&self) -> i64 {
        crate::support::snowflake::id_at_seconds(self.end_day_boundary().timestamp()) - 1
    }

    pub fn cache_fragment(&self) -> String {
        format!(
            "{};{}",
            datetime_to_s(&self.start_at),
            datetime_to_s(&self.end_at)
        )
    }
}

use chrono::TimeZone;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Labels {
    pub website: &'static str,
    pub media_storage: &'static str,
    pub generic_none: &'static str,
}

include!("dimension_i18n_data.rs");

impl Labels {
    pub fn for_locale(locale: &str) -> Self {
        let row = DASHBOARD_LABELS
            .iter()
            .find(|(candidate, _, _, _)| *candidate == locale)
            .or_else(|| {
                DASHBOARD_LABELS
                    .iter()
                    .find(|(candidate, _, _, _)| *candidate == "en")
            })
            .expect("the english labels are always present");
        Self {
            website: row.1,
            media_storage: row.2,
            generic_none: row.3,
        }
    }
}

pub fn account_domain_sql(include_subdomains: bool, domain_placeholder: &str) -> String {
    if include_subdomains {
        format!(
            "accounts.domain IN (SELECT domain FROM instances WHERE reverse('.' || domain) LIKE reverse('%.' || {domain_placeholder}::text))"
        )
    } else {
        format!("accounts.domain = {domain_placeholder}::text")
    }
}

pub fn generated_series_days(start_placeholder: &str, end_placeholder: &str) -> String {
    format!(
        "SELECT generate_series({start_placeholder}::timestamp, {end_placeholder}::timestamp, '1 day')::date AS period"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(start: &str, end: &str) -> Window {
        Window::new(
            DateTime::parse_from_rfc3339(start).unwrap(),
            DateTime::parse_from_rfc3339(end).unwrap(),
        )
    }

    #[test]
    fn the_cache_fragment_matches_ruby_datetime_to_s() {
        let window = window("2026-07-27T07:45:26.636076Z", "2026-07-30T07:45:26.637025Z");
        assert_eq!(
            window.cache_fragment(),
            "2026-07-27T07:45:26+00:00;2026-07-30T07:45:26+00:00"
        );
    }

    #[test]
    fn the_previous_period_is_adjacent() {
        let window = window("2026-07-27T00:00:00Z", "2026-07-30T00:00:00Z");
        assert_eq!(window.length_of_period(), 3);
        assert_eq!(
            window.previous_time_period(),
            (
                NaiveDate::from_ymd_opt(2026, 7, 23).unwrap(),
                NaiveDate::from_ymd_opt(2026, 7, 26).unwrap()
            )
        );
        assert_eq!(window.dates().len(), 4);
    }

    #[test]
    fn the_status_id_range_covers_every_id_of_the_last_day() {
        let window = window("2026-07-27T09:13:00Z", "2026-07-30T09:13:00Z");
        let start = DateTime::parse_from_rfc3339("2026-07-27T00:00:00Z").unwrap();
        let boundary = DateTime::parse_from_rfc3339("2026-07-31T00:00:00Z").unwrap();
        assert_eq!(
            window.earliest_status_id(),
            crate::support::snowflake::id_at_seconds(start.timestamp())
        );
        assert_eq!(
            window.latest_status_id(),
            crate::support::snowflake::id_at_seconds(boundary.timestamp()) - 1
        );
        let last_millisecond = crate::support::snowflake::id_at_seconds(boundary.timestamp() - 1)
            + (999 << 16)
            + 65_535;
        assert!(window.latest_status_id() >= last_millisecond);
    }

    #[test]
    fn params_canonicalize_in_sorted_key_order() {
        let params = Params::new()
            .with_text("domain", "example.com")
            .with("include_subdomains", ParamValue::Bool(true));
        assert_eq!(
            params.canonicalized(),
            "domain=example.com;include_subdomains=true"
        );
        assert_eq!(Params::new().canonicalized(), "");
    }

    #[test]
    fn a_json_false_flag_is_falsey_where_a_string_is_truthy() {
        let params = Params::new().with("include_subdomains", ParamValue::Bool(false));
        assert!(!params.truthy("include_subdomains"));
        let params = Params::new().with_text("include_subdomains", "false");
        assert!(params.truthy("include_subdomains"));
        assert!(!Params::new().truthy("include_subdomains"));
    }

    #[test]
    fn require_reports_a_missing_nested_hash() {
        let nested = Params::new().with_text("domain", "example.com");
        let params = Params::new().with("instance_accounts", ParamValue::Nested(nested.clone()));
        assert_eq!(params.require("instance_accounts").unwrap(), nested);
        assert_eq!(
            params.require("tag_uses"),
            Err(ParameterMissing("tag_uses".to_owned()))
        );
    }

    #[test]
    fn the_subdomain_predicate_matches_the_instance_scope() {
        assert_eq!(
            account_domain_sql(false, "$1"),
            "accounts.domain = $1::text"
        );
        assert!(account_domain_sql(true, "$1").contains("reverse('%.' || $1::text)"));
    }

    #[test]
    fn labels_fall_back_to_english() {
        assert_eq!(Labels::for_locale("en").website, "Website");
        assert_eq!(Labels::for_locale("zz").media_storage, "Media storage");
        assert!(!Labels::for_locale("fr").generic_none.is_empty());
    }
}
