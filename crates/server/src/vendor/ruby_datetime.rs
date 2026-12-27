use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Timelike, Utc};

use super::datetime_i18n_data::{LocaleDateTime, LOCALE_DATETIMES};

pub fn localized_datetime(value: NaiveDateTime, locale: &str) -> String {
    let data = locale_data(locale);
    format_localized(value, data.format, data)
}

pub fn localized_date(value: chrono::NaiveDate, locale: &str) -> String {
    let data = locale_data(locale);
    format_localized(
        value.and_hms_opt(0, 0, 0).unwrap_or_default(),
        data.date_format,
        data,
    )
}

pub fn localized_short_date(value: chrono::NaiveDate, locale: &str) -> String {
    let data = locale_data(locale);
    format_localized(
        value.and_hms_opt(0, 0, 0).unwrap_or_default(),
        data.short_date_format,
        data,
    )
}

pub fn localized_with_month_name(value: chrono::NaiveDate, locale: &str) -> String {
    let data = locale_data(locale);
    format_localized(
        value.and_hms_opt(0, 0, 0).unwrap_or_default(),
        data.with_month_name_format,
        data,
    )
}

pub fn localized_today(locale: &str) -> &'static str {
    locale_data(locale).today
}

pub fn locale_data(locale: &str) -> &'static LocaleDateTime {
    let direct = |candidate: &str| {
        LOCALE_DATETIMES
            .iter()
            .find(|data| data.locale == candidate)
    };
    direct(locale)
        .or_else(|| locale.split_once('-').and_then(|(base, _)| direct(base)))
        .or_else(|| direct("en"))
        .expect("generated datetime locales include en")
}

fn format_localized(value: NaiveDateTime, format: &str, data: &LocaleDateTime) -> String {
    let mut output = String::new();
    let mut characters = format.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            output.push(character);
            continue;
        }
        let unpadded = matches!(characters.clone().next(), Some('-'));
        if unpadded {
            characters.next();
        }
        let Some(directive) = characters.next() else {
            output.push('%');
            break;
        };
        match directive {
            '%' => output.push('%'),
            'a' => output.push_str(data.abbr_days[value.weekday().num_days_from_sunday() as usize]),
            'A' => output.push_str(data.days[value.weekday().num_days_from_sunday() as usize]),
            'b' => output.push_str(data.abbr_months[value.month0() as usize]),
            'B' => output.push_str(data.months[value.month0() as usize]),
            'd' if unpadded => output.push_str(&value.day().to_string()),
            'd' => output.push_str(&format!("{:02}", value.day())),
            'e' => output.push_str(&format!("{:2}", value.day())),
            'm' if unpadded => output.push_str(&value.month().to_string()),
            'm' => output.push_str(&format!("{:02}", value.month())),
            'Y' => output.push_str(&format!("{:04}", value.year())),
            'H' if unpadded => output.push_str(&value.hour().to_string()),
            'H' => output.push_str(&format!("{:02}", value.hour())),
            'l' => {
                let hour = match value.hour() % 12 {
                    0 => 12,
                    hour => hour,
                };
                output.push_str(&format!("{hour:2}"));
            }
            'M' => output.push_str(&format!("{:02}", value.minute())),
            'S' => output.push_str(&format!("{:02}", value.second())),
            'p' => output.push_str(if value.hour() < 12 { data.am } else { data.pm }),
            'R' => output.push_str(&format!("{:02}:{:02}", value.hour(), value.minute())),
            'z' => output.push_str("+0000"),
            'Z' => output.push_str("UTC"),
            other => {
                output.push('%');
                if unpadded {
                    output.push('-');
                }
                output.push(other);
            }
        }
    }
    output
}

pub fn parse_activitypub_datetime(value: &str) -> Option<NaiveDateTime> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }

    if let Ok(datetime) = DateTime::parse_from_rfc3339(value) {
        return Some(datetime.with_timezone(&Utc).naive_utc());
    }

    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        return date.and_hms_opt(0, 0, 0);
    }

    if let Ok(datetime) = DateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f %z") {
        return Some(datetime.with_timezone(&Utc).naive_utc());
    }

    if let Some(stripped) = value.strip_suffix(" UTC") {
        if let Ok(datetime) =
            NaiveDateTime::parse_from_str(stripped.trim_end(), "%Y-%m-%d %H:%M:%S%.f")
        {
            return Some(datetime);
        }
    }

    if let Some(expanded) = expand_wide_year(value) {
        if let Ok(datetime) = DateTime::parse_from_rfc3339(&expanded) {
            return Some(datetime.with_timezone(&Utc).naive_utc());
        }
        if let Ok(date) = NaiveDate::parse_from_str(&expanded, "%Y-%m-%d") {
            return date.and_hms_opt(0, 0, 0);
        }
        for format in NAIVE_FORMATS {
            if let Ok(datetime) = NaiveDateTime::parse_from_str(&expanded, format) {
                return Some(datetime);
            }
        }
        if let Ok(datetime) = DateTime::parse_from_str(&expanded, "%Y-%m-%dT%H:%M:%S%.f%z") {
            return Some(datetime.with_timezone(&Utc).naive_utc());
        }
    }

    for format in NAIVE_FORMATS {
        if let Ok(datetime) = NaiveDateTime::parse_from_str(value, format) {
            return Some(datetime);
        }
    }

    None
}

const NAIVE_FORMATS: [&str; 4] = [
    "%Y-%m-%dT%H:%M:%S%.f",
    "%Y-%m-%d %H:%M:%S%.f",
    "%Y-%m-%dT%H:%M:%S%.fZ",
    "%Y-%m-%d %H:%M:%S%.fZ",
];

fn expand_wide_year(value: &str) -> Option<String> {
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 4).then(|| format!("+{value}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wire_dates_and_normalizes_offsets() {
        assert_eq!(
            parse_activitypub_datetime("2026-03-04T05:06:07+02:00")
                .unwrap()
                .to_string(),
            "2026-03-04 03:06:07"
        );
        assert_eq!(
            parse_activitypub_datetime("2026-03-04")
                .unwrap()
                .to_string(),
            "2026-03-04 00:00:00"
        );
        assert!(parse_activitypub_datetime("garbage").is_none());
        assert!(parse_activitypub_datetime("   ").is_none());
    }

    #[test]
    fn localized_datetimes_match_the_rails_oracle() {
        let value = NaiveDate::from_ymd_opt(2025, 12, 1)
            .unwrap()
            .and_hms_opt(12, 34, 56)
            .unwrap();
        for (locale, expected, today) in [
            ("en", "Dec 01, 2025, 12:34", "today"),
            ("fr", "01 déc. 2025, 12:34", "aujourd’hui"),
            ("fi", "1.12.2025 klo 12.34", "tänään"),
            ("ur", "سوموار، 01 دسمبر 2025، شام 12:34 UTC", "today"),
            ("zh-CN", "2025年12月01日 12:34", "今天"),
            ("af", "Maan, 01 Des 2025 12:34:56 +0000", "today"),
            ("sk", "Dec 01, 12:34, 12:34", "dnes"),
        ] {
            assert_eq!(localized_datetime(value, locale), expected, "{locale}");
            assert_eq!(localized_today(locale), today, "{locale}");
        }
    }
}

pub fn time_iso8601(seconds: i64) -> Option<String> {
    let stamp = chrono::DateTime::from_timestamp(seconds, 0)?;
    Some(naive_time_iso8601(stamp.naive_utc()))
}

pub fn naive_time_iso8601(value: NaiveDateTime) -> String {
    value.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// `Time#as_json`: `xmlschema(3)` in UTC, as Rails renders times in JSON.
pub fn json_time(value: chrono::DateTime<chrono::Utc>) -> String {
    value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn time_iso8601_millis(seconds: i64, nanos: u32) -> Option<String> {
    let stamp = chrono::DateTime::from_timestamp(seconds, 0)?;
    Some(format!(
        "{}.{:03}Z",
        stamp.format("%Y-%m-%dT%H:%M:%S"),
        nanos / 1_000_000
    ))
}

pub const GREGORIAN_REFORM_SECONDS: i64 = -12_219_292_800;

pub fn datetime_iso8601(seconds: i64) -> Option<String> {
    if seconds < GREGORIAN_REFORM_SECONDS {
        return None;
    }
    let stamp = chrono::DateTime::from_timestamp(seconds, 0)?;
    Some(stamp.format("%Y-%m-%dT%H:%M:%S+00:00").to_string())
}

#[cfg(test)]
mod iso8601_format_tests {
    use super::*;

    #[test]
    fn the_two_formatters_differ_in_their_zone_spelling() {
        assert_eq!(
            time_iso8601(1_700_000_000).as_deref(),
            Some("2023-11-14T22:13:20Z")
        );
        assert_eq!(
            datetime_iso8601(1_700_000_000).as_deref(),
            Some("2023-11-14T22:13:20+00:00")
        );
    }

    #[test]
    fn sub_second_precision_is_dropped_or_truncated() {
        assert_eq!(
            time_iso8601_millis(1_700_000_000, 999_999_000).as_deref(),
            Some("2023-11-14T22:13:20.999Z")
        );
        assert_eq!(
            time_iso8601_millis(1_700_000_000, 500_000_000).as_deref(),
            Some("2023-11-14T22:13:20.500Z")
        );
    }

    #[test]
    fn pre_epoch_and_far_future_instants_format() {
        assert_eq!(time_iso8601(-1).as_deref(), Some("1969-12-31T23:59:59Z"));
        assert_eq!(
            time_iso8601(253_402_300_799).as_deref(),
            Some("9999-12-31T23:59:59Z")
        );
        assert_eq!(
            datetime_iso8601(-1).as_deref(),
            Some("1969-12-31T23:59:59+00:00")
        );
    }

    #[test]
    fn the_datetime_formatter_stops_at_the_gregorian_reform() {
        assert!(datetime_iso8601(GREGORIAN_REFORM_SECONDS).is_some());
        assert_eq!(datetime_iso8601(GREGORIAN_REFORM_SECONDS - 1), None);
        assert_eq!(datetime_iso8601(-62_135_596_800), None);

        assert_eq!(
            time_iso8601(-62_135_596_800).as_deref(),
            Some("0001-01-01T00:00:00Z")
        );
    }
}
