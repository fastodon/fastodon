const FALSE_VALUES: [&str; 7] = ["0", "f", "F", "false", "FALSE", "off", "OFF"];

#[derive(Debug, Clone, Copy)]
pub enum Value<'a> {
    Nil,
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(&'a str),
    Symbol(&'a str),
    Other,
}

pub fn cast_value(value: Value<'_>) -> Option<bool> {
    match value {
        Value::Nil | Value::String("") => None,
        Value::Bool(false) | Value::Integer(0) => Some(false),
        Value::String(text) | Value::Symbol(text) if FALSE_VALUES.contains(&text) => Some(false),
        Value::Bool(true)
        | Value::Integer(_)
        | Value::Float(_)
        | Value::String(_)
        | Value::Symbol(_)
        | Value::Other => Some(true),
    }
}

pub fn cast(value: Option<&str>) -> Option<bool> {
    cast_value(value.map_or(Value::Nil, Value::String))
}

pub fn truthy(value: Option<&str>) -> bool {
    matches!(cast(value), Some(true))
}

pub fn cast_json(value: &serde_json::Value) -> Option<bool> {
    let value = match value {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(value) => Value::Bool(*value),
        serde_json::Value::Number(value) if value.is_i64() || value.is_u64() => {
            Value::Integer(value.as_i64().unwrap_or(i64::MAX))
        }
        serde_json::Value::Number(value) => Value::Float(value.as_f64().unwrap_or(f64::NAN)),
        serde_json::Value::String(value) => Value::String(value),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => Value::Other,
    };
    cast_value(value)
}

pub fn truthy_json(value: &serde_json::Value) -> bool {
    matches!(cast_json(value), Some(true))
}

/// `ActiveModel::Type::ImmutableString#cast_value` for a decoded JSON value: `nil` stays `nil`,
/// `true` and `false` become "t" and "f", anything else its `to_s` (`inspect` for a Hash or
/// an Array).
pub fn cast_string_json(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Bool(true) => Some("t".to_owned()),
        serde_json::Value::Bool(false) => Some("f".to_owned()),
        other => Some(crate::vendor::psych::inspect(&ruby_object(other))),
    }
}

/// `to_s` of the Ruby object `JSON.parse` makes of a JSON value.
pub fn json_to_s(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Bool(flag) => flag.to_string(),
        other => crate::vendor::psych::inspect(&ruby_object(other)),
    }
}

/// The Ruby object `JSON.parse` makes of a JSON value.
fn ruby_object(value: &serde_json::Value) -> crate::vendor::psych::Value {
    use crate::vendor::psych::Value as Ruby;
    match value {
        serde_json::Value::Null => Ruby::Null,
        serde_json::Value::Bool(flag) => Ruby::Bool(*flag),
        serde_json::Value::Number(number) if number.is_i64() || number.is_u64() => {
            Ruby::Int(number.to_string())
        }
        serde_json::Value::Number(number) => Ruby::Float(number.as_f64().unwrap_or(f64::NAN)),
        serde_json::Value::String(text) => Ruby::Str(text.clone()),
        serde_json::Value::Array(items) => Ruby::Array(items.iter().map(ruby_object).collect()),
        serde_json::Value::Object(map) => Ruby::Hash(
            map.iter()
                .map(|(key, value)| (Ruby::Str(key.clone()), ruby_object(value)))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn string_casts_match_active_model() {
        // Outputs of `ActiveModel::Type::String.new.cast(JSON.parse(json))`.
        for (json, expected) in [
            ("null", None),
            ("\"a\"", Some("a")),
            ("true", Some("t")),
            ("false", Some("f")),
            ("5", Some("5")),
            ("1.5", Some("1.5")),
            ("1e20", Some("1.0e+20")),
            ("[1, \"a\\\"b\", null]", Some("[1, \"a\\\"b\", nil]")),
            (
                "{\"k\": {\"n\": [true]}}",
                Some("{\"k\" => {\"n\" => [true]}}"),
            ),
            ("{}", Some("{}")),
        ] {
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(cast_string_json(&value).as_deref(), expected, "{json}");
        }
    }

    use super::*;

    #[test]
    fn cast_semantics() {
        assert_eq!(cast(None), None);
        assert_eq!(cast(Some("")), None);
        for f in ["0", "f", "F", "false", "FALSE", "off", "OFF"] {
            assert_eq!(cast(Some(f)), Some(false), "{f}");
        }
        for t in [
            "no", "n", "False", "Off", " false ", "00", "on", "1", "true", " ",
        ] {
            assert_eq!(cast(Some(t)), Some(true), "{t}");
        }
    }

    #[test]
    fn truthy_treats_nil_and_false_as_falsey() {
        assert!(!truthy(None));
        assert!(!truthy(Some("")));
        assert!(!truthy(Some("false")));
        assert!(truthy(Some("no")));
        assert!(truthy(Some("1")));
    }

    #[test]
    fn non_string_values_follow_the_false_value_set() {
        assert_eq!(cast_value(Value::Bool(false)), Some(false));
        assert_eq!(cast_value(Value::Integer(0)), Some(false));
        assert_eq!(cast_value(Value::Float(0.0)), Some(true));
        assert_eq!(cast_value(Value::Symbol("off")), Some(false));
        assert_eq!(cast_value(Value::Symbol("")), Some(true));
        assert_eq!(cast_value(Value::Other), Some(true));
    }
}

use crate::vendor::ruby_coerce;
use crate::vendor::ruby_string::is_blank;

fn numeric_string(value: &str) -> bool {
    let mut chars = value.chars().peekable();
    while chars
        .peek()
        .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'))
    {
        chars.next();
    }
    if chars.peek().is_some_and(|c| matches!(c, '+' | '-')) {
        chars.next();
    }
    chars.peek().is_some_and(char::is_ascii_digit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastInteger {
    In(i64),
    OutOfRange,
}

pub fn cast_integer(value: &str) -> Option<CastInteger> {
    if is_blank(value) {
        return None;
    }
    Some(match ruby_coerce::to_i_checked(value) {
        Ok(parsed) => CastInteger::In(parsed),
        Err(_) => CastInteger::OutOfRange,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeError;

pub fn serialize_integer(value: &str) -> Result<Option<i64>, RangeError> {
    if !numeric_string(value) {
        return Ok(None);
    }
    match cast_integer(value) {
        None => Ok(None),
        Some(CastInteger::In(parsed)) => Ok(Some(parsed)),
        Some(CastInteger::OutOfRange) => Err(RangeError),
    }
}

pub fn id_lookup_value(value: &str) -> Option<i64> {
    serialize_integer(value).ok().flatten()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiparameterDate {
    Absent,
    Assigned(Option<chrono::NaiveDate>),
    Invalid,
}

enum Part {
    Int(i64),
    Float(f64),
    Str(String),
}

const MONTH_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

pub fn multiparameter_date(
    attributes: &serde_json::Map<String, serde_json::Value>,
    attribute: &str,
) -> MultiparameterDate {
    let mut parts: std::collections::BTreeMap<i64, Option<Part>> =
        std::collections::BTreeMap::new();
    for (key, value) in attributes {
        let Some(inner) = key
            .strip_prefix(attribute)
            .and_then(|rest| rest.strip_prefix('('))
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            continue;
        };
        let (digits, kind) = match inner.as_bytes().last() {
            Some(b'i') => (&inner[..inner.len() - 1], Some('i')),
            Some(b'f') => (&inner[..inner.len() - 1], Some('f')),
            _ => (inner, None),
        };
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let raw = match value {
            serde_json::Value::String(value) => value.clone(),
            serde_json::Value::Number(value) => value.to_string(),
            _ => continue,
        };
        let part = (!raw.is_empty()).then(|| match kind {
            Some('i') => Part::Int(ruby_coerce::to_i(&raw)),
            Some(_) => Part::Float(ruby_coerce::to_f(&raw)),
            None => Part::Str(raw),
        });
        let slot = parts.entry(ruby_coerce::to_i(digits)).or_insert(None);
        if slot.is_none() {
            *slot = part;
        }
    }

    if parts.is_empty() {
        return MultiparameterDate::Absent;
    }
    if [1, 2, 3]
        .iter()
        .any(|position| !matches!(parts.get(position), Some(Some(_))))
    {
        return MultiparameterDate::Assigned(None);
    }
    let args: Vec<Option<&Part>> = parts.values().map(Option::as_ref).collect();
    match time_utc_date(&args) {
        Some(date) => MultiparameterDate::Assigned(Some(date)),
        None => MultiparameterDate::Invalid,
    }
}

fn part_integer(part: &Part) -> Option<i64> {
    match part {
        Part::Int(value) => Some(*value),
        Part::Float(value) => (value.is_finite() && value.fract() == 0.0).then_some(*value as i64),
        Part::Str(value) => value.trim().parse().ok(),
    }
}

fn part_month(part: &Part) -> Option<i64> {
    if let Part::Str(value) = part {
        if let Some(index) = MONTH_NAMES
            .iter()
            .position(|name| value.len() == 3 && name.eq_ignore_ascii_case(value))
        {
            return Some(index as i64 + 1);
        }
    }
    part_integer(part)
}

fn time_utc_date(args: &[Option<&Part>]) -> Option<chrono::NaiveDate> {
    if args.len() > 7 {
        return None;
    }
    let arg = |index: usize, parse: fn(&Part) -> Option<i64>, default: i64| match args
        .get(index)
        .copied()
        .flatten()
    {
        Some(part) => parse(part),
        None => Some(default),
    };
    let year = i32::try_from(args.first().copied().flatten().and_then(part_integer)?).ok()?;
    let mut mon = arg(1, part_month, 1)?;
    let mut mday = arg(2, part_integer, 1)?;
    let hour = arg(3, part_integer, 0)?;
    let min = arg(4, part_integer, 0)?;
    let sec = arg(5, part_integer, 0)?;
    if !(0..16).contains(&mon)
        || !(0..32).contains(&mday)
        || !(0..32).contains(&hour)
        || !(0..64).contains(&min)
        || !(0..64).contains(&sec)
    {
        return None;
    }
    match mon {
        2 => {
            let days = if chrono::NaiveDate::from_ymd_opt(year, 2, 29).is_some() {
                29
            } else {
                28
            };
            if mday > days {
                mday -= days;
                mon += 1;
            }
        }
        4 | 6 | 9 | 11 if mday == 31 => {
            mon += 1;
            mday = 1;
        }
        _ => {}
    }
    let (min_max, sec_max) = if hour == 24 { (0, 0) } else { (59, 60) };
    if !(1..=12).contains(&mon)
        || !(1..=31).contains(&mday)
        || hour > 24
        || min > min_max
        || sec > sec_max
    {
        return None;
    }
    let date = chrono::NaiveDate::from_ymd_opt(year, mon as u32, mday as u32)?;
    date.checked_add_days(chrono::Days::new(
        ((hour * 3600 + min * 60 + sec) / 86_400) as u64,
    ))
}

#[cfg(test)]
mod multiparameter_tests {
    use super::{multiparameter_date, MultiparameterDate};

    fn date(pairs: &[(&str, &str)]) -> MultiparameterDate {
        let attributes = pairs
            .iter()
            .map(|(key, value)| (format!("date_of_birth{key}"), serde_json::json!(value)))
            .collect();
        multiparameter_date(&attributes, "date_of_birth")
    }

    #[test]
    fn matches_active_record_multiparameter_assignment() {
        let invalid = MultiparameterDate::Invalid;
        type Case = (
            &'static [(&'static str, &'static str)],
            Option<&'static str>,
        );
        let cases: &[Case] = &[
            (
                &[("(1i)", "2000"), ("(2i)", "1"), ("(3i)", "15")],
                Some("2000-01-15"),
            ),
            (
                &[("(1i)", "2001"), ("(2i)", "2"), ("(3i)", "29")],
                Some("2001-03-01"),
            ),
            (
                &[("(1i)", "2000"), ("(2i)", "2"), ("(3i)", "31")],
                Some("2000-03-02"),
            ),
            (
                &[("(1i)", "2000"), ("(2i)", "4"), ("(3i)", "31")],
                Some("2000-05-01"),
            ),
            (
                &[("(1i)", "abc"), ("(2i)", "5x"), ("(3i)", " 7")],
                Some("0000-05-07"),
            ),
            (
                &[("(1i)", "2000"), ("(2)", "feb"), ("(3i)", "3")],
                Some("2000-02-03"),
            ),
            (
                &[
                    ("(1i)", "2000"),
                    ("(2i)", "12"),
                    ("(3i)", "31"),
                    ("(4i)", "24"),
                ],
                Some("2001-01-01"),
            ),
            (
                &[
                    ("(1i)", "2000"),
                    ("(2i)", "1"),
                    ("(3i)", "1"),
                    ("(4i)", "23"),
                    ("(5i)", "59"),
                    ("(6i)", "60"),
                ],
                Some("2000-01-02"),
            ),
            (
                &[("(1i)", "1900"), ("(2i)", "2"), ("(3i)", "29")],
                Some("1900-03-01"),
            ),
        ];
        for (pairs, expected) in cases {
            assert_eq!(
                date(pairs),
                MultiparameterDate::Assigned(expected.map(|value| value.parse().unwrap())),
                "{pairs:?}"
            );
        }
        for pairs in [
            &[("(1i)", "2019"), ("(2i)", "32"), ("(3i)", "01")][..],
            &[("(1i)", "2000"), ("(2i)", "13"), ("(3i)", "1")],
            &[("(1i)", "2000"), ("(2i)", "0"), ("(3i)", "1")],
            &[("(1i)", "2000"), ("(2i)", "1"), ("(3i)", "0")],
            &[("(1i)", "2000"), ("(2i)", "1"), ("(3i)", "32")],
            &[("(1i)", "2000"), ("(2i)", "-1"), ("(3i)", "1")],
            &[("(1i)", "2000"), ("(2i)", "feb"), ("(3i)", "3")],
            &[
                ("(1i)", "2000"),
                ("(2i)", "12"),
                ("(3i)", "31"),
                ("(4i)", "24"),
                ("(5i)", "1"),
            ],
            &[
                ("(1i)", "2000"),
                ("(2i)", "6"),
                ("(3i)", "7"),
                ("(0i)", "1999"),
            ],
        ] {
            assert_eq!(date(pairs), invalid, "{pairs:?}");
        }
        assert_eq!(
            date(&[("(1i)", ""), ("(2i)", ""), ("(3i)", "")]),
            MultiparameterDate::Assigned(None)
        );
        assert_eq!(
            date(&[("(1i)", "2000"), ("(2i)", ""), ("(3i)", "5")]),
            MultiparameterDate::Assigned(None)
        );
        assert_eq!(date(&[]), MultiparameterDate::Absent);
    }
}
