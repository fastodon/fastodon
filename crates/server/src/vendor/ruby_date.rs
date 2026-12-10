use crate::vendor::ruby_string::is_blank;
use std::sync::OnceLock;

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime};
use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateError;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub year: Option<i32>,
    pub mon: Option<u32>,
    pub mday: Option<u32>,
    pub yday: Option<u32>,
    pub cwyear: Option<i32>,
    pub cweek: Option<u32>,
    pub cwday: Option<u32>,
    pub hour: Option<u32>,
    pub min: Option<u32>,
    pub sec: Option<u32>,
    pub sec_fraction: Option<f64>,
    pub offset: Option<i32>,
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn month_from_name(value: &str) -> Option<u32> {
    let lowered = value.to_ascii_lowercase();
    MONTHS
        .iter()
        .position(|month| lowered.starts_with(month))
        .map(|index| index as u32 + 1)
}

fn named_zone_offset(value: &str) -> Option<i32> {
    match value.to_ascii_lowercase().as_str() {
        "utc" | "ut" | "gmt" | "z" => Some(0),
        "est" => Some(-5 * 3600),
        "edt" => Some(-4 * 3600),
        "cst" => Some(-6 * 3600),
        "cdt" => Some(-5 * 3600),
        "mst" => Some(-7 * 3600),
        "mdt" => Some(-6 * 3600),
        "pst" => Some(-8 * 3600),
        "pdt" => Some(-7 * 3600),
        _ => None,
    }
}

fn zone_offset(value: &str) -> Option<i32> {
    let trimmed = value.trim();
    if let Some(offset) = named_zone_offset(trimmed) {
        return Some(offset);
    }
    let (sign, rest) = match trimmed.strip_prefix('+') {
        Some(rest) => (1, rest),
        None => {
            let rest = trimmed.strip_prefix('-')?;
            (-1, rest)
        }
    };
    let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
    let (hours, minutes) = match digits.len() {
        1 | 2 => (digits.parse::<i32>().ok()?, 0),
        3 => (
            digits[..1].parse::<i32>().ok()?,
            digits[1..].parse::<i32>().ok()?,
        ),
        4 => (
            digits[..2].parse::<i32>().ok()?,
            digits[2..].parse::<i32>().ok()?,
        ),
        6 => (
            digits[..2].parse::<i32>().ok()?,
            digits[2..4].parse::<i32>().ok()?,
        ),
        _ => return None,
    };
    Some(sign * (hours * 3600 + minutes * 60))
}

fn time_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r"(?ix)
            (?P<hour>\d{1,2})
            :(?P<min>\d{1,2})
            (?: :(?P<sec>\d{1,2}) (?: [.,](?P<frac>\d+) )? )?
            \s*
            (?P<zone>z|[+-]\d{1,2}(?::?\d{2})?|[a-z]{2,5})?
            ",
        )
        .expect("valid time pattern")
    })
}

fn basic_time_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r"(?ix)
            T(?P<hour>\d{2})(?P<min>\d{2})(?P<sec>\d{2})
            (?: [.,](?P<frac>\d+) )?
            \s*
            (?P<zone>z|[+-]\d{1,2}(?::?\d{2})?|[a-z]{2,5})?
            ",
        )
        .expect("valid basic time pattern")
    })
}

fn iso_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r"(?x) (?P<year>[-+]?\d{2,}) - (?P<mon>\d{1,2}) - (?P<mday>\d{1,2}) (?:[^0-9]|$)",
        )
        .expect("valid iso pattern")
    })
}

fn slash_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r"(?x) (?P<year>[-+]?\d{4,}) / (?P<mon>\d{1,2}) / (?P<mday>\d{1,2}) (?:[^0-9]|$)",
        )
        .expect("valid slash pattern")
    })
}

fn eu_numeric_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?x) \b (?P<mday>\d{1,2}) - (?P<mon>\d{1,2}) - (?P<year>[-+]?\d{4,}) \b")
            .expect("valid eu pattern")
    })
}

fn basic_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?x) \b (?P<year>\d{4}) (?P<mon>\d{2}) (?P<mday>\d{2}) \b")
            .expect("valid basic pattern")
    })
}

fn ordinal_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?x) \b (?P<year>[-+]?\d{4,}) - (?P<yday>\d{3}) \b")
            .expect("valid ordinal pattern")
    })
}

fn week_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?ix) \b (?P<year>[-+]?\d{4,}) -? W (?P<week>\d{2}) -? (?P<wday>\d)? \b")
            .expect("valid week pattern")
    })
}

fn eu_text_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r"(?ix) \b (?P<mday>\d{1,2}) (?:st|nd|rd|th)? \s* (?:of\s*)?
            (?P<mon>jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*
            \s*,? \s* (?P<year>[-+]?\d{2,}) \b",
        )
        .expect("valid eu text pattern")
    })
}

fn us_text_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r"(?ix) \b (?P<mon>jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*
            \s* (?P<mday>\d{1,2}) (?:st|nd|rd|th)? \s*,? \s* (?P<year>[-+]?\d{2,}) \b",
        )
        .expect("valid us text pattern")
    })
}

fn strip_day_name(input: &str) -> String {
    let lowered = input.trim_start().to_ascii_lowercase();
    for day in DAYS {
        if lowered.starts_with(day) {
            let rest = &input.trim_start()[day.len()..];
            let rest = rest.trim_start_matches(|c: char| c.is_alphabetic());
            return rest.trim_start_matches([',', ' ', '\t']).to_owned();
        }
    }
    input.to_owned()
}

pub fn parse(input: &str) -> Option<Parsed> {
    let source = strip_day_name(input.trim());
    let mut parsed = Parsed::default();

    let matched = basic_time_pattern()
        .captures(&source)
        .or_else(|| time_pattern().captures(&source));

    let normalized = match matched {
        Some(captures) => {
            apply_time(&mut parsed, &captures);
            let span = captures.get(0).expect("the whole match");
            let mut rest = source[..span.start()].to_owned();
            rest.push_str(&source[span.end()..]);
            rest
        }
        None => source,
    };

    if let Some(captures) = week_pattern().captures(&normalized) {
        parsed.cwyear = captures.name("year")?.as_str().parse().ok();
        parsed.cweek = captures.name("week")?.as_str().parse().ok();
        parsed.cwday = captures
            .name("wday")
            .and_then(|value| value.as_str().parse().ok());
    } else if let Some(captures) = eu_numeric_pattern().captures(&normalized) {
        parsed.mday = captures.name("mday")?.as_str().parse().ok();
        parsed.mon = captures.name("mon")?.as_str().parse().ok();
        parsed.year = captures.name("year")?.as_str().parse().ok();
    } else if let Some(captures) = iso_pattern().captures(&normalized) {
        parsed.year = captures.name("year")?.as_str().parse().ok();
        parsed.mon = captures.name("mon")?.as_str().parse().ok();
        parsed.mday = captures.name("mday")?.as_str().parse().ok();
    } else if let Some(captures) = slash_pattern().captures(&normalized) {
        parsed.year = captures.name("year")?.as_str().parse().ok();
        parsed.mon = captures.name("mon")?.as_str().parse().ok();
        parsed.mday = captures.name("mday")?.as_str().parse().ok();
    } else if let Some(captures) = eu_text_pattern().captures(&normalized) {
        parsed.mday = captures.name("mday")?.as_str().parse().ok();
        parsed.mon = month_from_name(captures.name("mon")?.as_str());
        parsed.year = captures.name("year")?.as_str().parse().ok();
    } else if let Some(captures) = us_text_pattern().captures(&normalized) {
        parsed.mon = month_from_name(captures.name("mon")?.as_str());
        parsed.mday = captures.name("mday")?.as_str().parse().ok();
        parsed.year = captures.name("year")?.as_str().parse().ok();
    } else if let Some(captures) = ordinal_pattern().captures(&normalized) {
        parsed.year = captures.name("year")?.as_str().parse().ok();
        parsed.yday = captures.name("yday")?.as_str().parse().ok();
    } else if let Some(captures) = basic_pattern().captures(&normalized) {
        parsed.year = captures.name("year")?.as_str().parse().ok();
        parsed.mon = captures.name("mon")?.as_str().parse().ok();
        parsed.mday = captures.name("mday")?.as_str().parse().ok();
    }

    Some(parsed)
}

fn apply_time(parsed: &mut Parsed, captures: &regex::Captures<'_>) {
    parsed.hour = captures
        .name("hour")
        .and_then(|value| value.as_str().parse().ok());
    parsed.min = captures
        .name("min")
        .and_then(|value| value.as_str().parse().ok());
    parsed.sec = captures
        .name("sec")
        .and_then(|value| value.as_str().parse().ok());
    parsed.sec_fraction = captures.name("frac").and_then(|value| {
        let digits = value.as_str();
        format!("0.{digits}").parse::<f64>().ok()
    });
    parsed.offset = captures
        .name("zone")
        .and_then(|value| zone_offset(value.as_str()));
}

fn civil_from(parsed: &Parsed) -> Option<NaiveDate> {
    if let (Some(year), Some(mon), Some(mday)) = (parsed.year, parsed.mon, parsed.mday) {
        return NaiveDate::from_ymd_opt(year, mon, mday);
    }
    if let (Some(year), Some(yday)) = (parsed.year, parsed.yday) {
        return NaiveDate::from_yo_opt(year, yday);
    }
    if let (Some(cwyear), Some(cweek)) = (parsed.cwyear, parsed.cweek) {
        let cwday = parsed.cwday.unwrap_or(1);
        let weekday = chrono::Weekday::try_from(cwday.checked_sub(1)? as u8).ok()?;
        return NaiveDate::from_isoywd_opt(cwyear, cweek, weekday);
    }
    None
}

pub fn to_date(value: &str) -> Result<Option<NaiveDate>, DateError> {
    if is_blank(value) {
        return Ok(None);
    }
    let parsed = parse(value).ok_or(DateError)?;
    civil_from(&parsed).map(Some).ok_or(DateError)
}

pub fn to_datetime(value: &str) -> Result<Option<DateTime<FixedOffset>>, DateError> {
    if is_blank(value) {
        return Ok(None);
    }
    let parsed = parse(value).ok_or(DateError)?;
    let date = civil_from(&parsed).ok_or(DateError)?;

    let hour = parsed.hour.unwrap_or(0);
    let min = parsed.min.unwrap_or(0);
    if hour > 24 || min > 59 {
        return Err(DateError);
    }
    let sec = parsed.sec.unwrap_or(0).min(59);
    let nanos = parsed
        .sec_fraction
        .map(|fraction| (fraction * 1_000_000_000.0).round() as u32)
        .unwrap_or(0);

    let time = NaiveTime::from_hms_nano_opt(hour, min, sec, nanos).ok_or(DateError)?;
    let offset_seconds = parsed
        .offset
        .filter(|seconds| seconds.abs() < 24 * 3600)
        .unwrap_or(0);
    let offset = FixedOffset::east_opt(offset_seconds).ok_or(DateError)?;

    NaiveDateTime::new(date, time)
        .and_local_timezone(offset)
        .single()
        .map(Some)
        .ok_or(DateError)
}

pub fn iso8601_nanos(value: &DateTime<FixedOffset>) -> String {
    let date = value.date_naive();
    let sign = if date.year() < 0 { "-" } else { "" };
    format!(
        "{sign}{:04}-{:02}-{:02}T{}",
        date.year().abs(),
        date.month(),
        date.day(),
        value.format("%H:%M:%S%.9f%:z")
    )
}

pub fn iso8601_date(value: &NaiveDate) -> String {
    let sign = if value.year() < 0 { "-" } else { "" };
    format!(
        "{sign}{:04}-{:02}-{:02}",
        value.year().abs(),
        value.month(),
        value.day()
    )
}
