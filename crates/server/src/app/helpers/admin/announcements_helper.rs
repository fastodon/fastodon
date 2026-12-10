use chrono::{DateTime, TimeZone};

pub const DATETIME_PATTERN: &str = "[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}(:[0-9]{2}){1,2}";

pub fn datetime_pattern() -> &'static str {
    DATETIME_PATTERN
}

pub fn datetime_placeholder<Tz>(now: DateTime<Tz>) -> String
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    now.format("%FT%R").to_string()
}
