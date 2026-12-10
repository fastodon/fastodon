pub use mastodon_core::hashtag_normalizer::{
    fold as fold_to_ascii, normalize as normalize_hashtag,
};
use serde_json::Value;

const FALSE_VALUES: [&str; 7] = ["0", "f", "F", "false", "FALSE", "off", "OFF"];

pub fn is_truthy(value: &str) -> bool {
    !value.is_empty() && !FALSE_VALUES.contains(&value)
}

pub fn is_truthy_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => is_truthy(value),
        Value::Array(_) | Value::Object(_) => true,
    }
}

pub fn first_param(value: &Value) -> Option<String> {
    match value {
        Value::Array(values) => values.first().map(json_to_string),
        Value::String(string) => Some(string.clone()),
        Value::Null => None,
        other => Some(json_to_string(other)),
    }
}

fn json_to_string(value: &Value) -> String {
    match value {
        Value::String(string) => string.clone(),
        Value::Null => "null".to_owned(),
        other => other.to_string(),
    }
}

fn js_parse_int(value: &str) -> Option<i64> {
    let s = value.trim_start_matches(is_ecmascript_whitespace);
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };

    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }

    let magnitude: i128 = digits[..end].parse().ok()?;
    let signed = if negative { -magnitude } else { magnitude };
    i64::try_from(signed).ok()
}

pub(crate) fn is_ecmascript_whitespace(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'..='\u{000d}'
            | '\u{0020}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

pub fn parse_int_from_env_value(
    value: Option<&str>,
    default_value: i64,
    variable_name: &str,
) -> Result<i64, String> {
    match value {
        Some(value) if !value.is_empty() => js_parse_int(value)
            .ok_or_else(|| format!("Invalid {variable_name} environment variable: {value}")),
        _ => Ok(default_value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_covers_the_js_table() {
        const NON_ASCII: &str = "ÀÁÂÃÄÅàáâãäåĀāĂăĄąÇçĆćĈĉĊċČčÐðĎďĐđÈÉÊËèéêëĒēĔĕĖėĘęĚěĜĝĞğĠġĢģĤĥĦħÌÍÎÏìíîïĨĩĪīĬĭĮįİıĴĵĶķĸĹĺĻļĽľĿŀŁłÑñŃńŅņŇňŉŊŋÒÓÔÕÖØòóôõöøŌōŎŏŐőŔŕŖŗŘřŚśŜŝŞşŠšſŢţŤťŦŧÙÚÛÜùúûüŨũŪūŬŭŮůŰűŲųŴŵÝýÿŶŷŸŹźŻżŽž";
        const EQUIVALENT: &str = "AAAAAAaaaaaaAaAaAaCcCcCcCcCcDdDdDdEEEEeeeeEeEeEeEeEeGgGgGgGgHhHhIIIIiiiiIiIiIiIiIiJjKkkLlLlLlLlLlNnNnNnNnnNnOOOOOOooooooOoOoOoRrRrRrSsSsSsSssTtTtTtUUUUuuuuUuUuUuUuUuUuWwYyyYyYZzZzZz";

        assert_eq!(NON_ASCII.chars().count(), EQUIVALENT.chars().count());

        for (from, to) in NON_ASCII.chars().zip(EQUIVALENT.chars()) {
            assert_eq!(
                fold_to_ascii(&from.to_string()),
                to.to_string(),
                "folding {from:?}"
            );
        }
    }

    #[test]
    fn is_truthy_matches_js() {
        for falsy in ["", "0", "f", "F", "false", "FALSE", "off", "OFF"] {
            assert!(!is_truthy(falsy), "expected {falsy:?} to be falsy");
        }
        for truthy in ["1", "t", "true", "TRUE", "on", "yes", "anything"] {
            assert!(is_truthy(truthy), "expected {truthy:?} to be truthy");
        }
        assert!(is_truthy("False"));
        assert!(is_truthy("Off"));
    }

    #[test]
    fn is_truthy_covers_the_unknown_json_domain() {
        for value in [
            serde_json::json!(null),
            serde_json::json!(false),
            serde_json::json!(0),
            serde_json::json!(0.0),
            serde_json::json!(""),
            serde_json::json!("false"),
        ] {
            assert!(!is_truthy_value(&value), "{value}");
        }

        for value in [
            serde_json::json!(true),
            serde_json::json!(1),
            serde_json::json!(-1),
            serde_json::json!("False"),
            serde_json::json!([]),
            serde_json::json!({}),
        ] {
            assert!(is_truthy_value(&value), "{value}");
        }
    }

    #[test]
    fn first_param_takes_the_array_head_or_scalar() {
        assert_eq!(
            first_param(&serde_json::json!(["a", "b"])).as_deref(),
            Some("a")
        );
        assert_eq!(first_param(&serde_json::json!("a")).as_deref(), Some("a"));
        assert_eq!(first_param(&serde_json::json!([])), None);
        assert_eq!(first_param(&serde_json::json!(null)), None);
    }

    #[test]
    fn folds_accented_latin() {
        assert_eq!(fold_to_ascii("Ærøskøbing"), "Ærøskøbing".replace('ø', "o"));
        assert_eq!(fold_to_ascii("àéîõü"), "aeiou");
        assert_eq!(fold_to_ascii("Þjóð"), "Þjod");
        assert_eq!(fold_to_ascii("ascii"), "ascii");
        assert_eq!(fold_to_ascii(""), "");
        assert_eq!(fold_to_ascii("日本語"), "日本語");
    }

    #[test]
    fn normalizes_hashtags() {
        assert_eq!(normalize_hashtag("Hashtag"), "hashtag");
        assert_eq!(normalize_hashtag("hashtag"), "hashtag");
        assert_eq!(normalize_hashtag("Ｈａｓｈｔａｇ"), "hashtag");
        assert_eq!(normalize_hashtag("with-punctuation!"), "withpunctuation");
        assert_eq!(normalize_hashtag("under_score"), "under_score");
        assert_eq!(normalize_hashtag("café"), "cafe");
        assert_eq!(normalize_hashtag("日本語"), "日本語");
        assert_eq!(normalize_hashtag("123"), "123");
        assert_eq!(normalize_hashtag("a\u{30fb}b"), "a\u{30fb}b");
        assert_eq!(normalize_hashtag("a\u{e47}b"), "a\u{e47}b");
        assert_eq!(normalize_hashtag("\u{915}\u{93e}"), "\u{915}\u{93e}");
        assert_eq!(normalize_hashtag("l·l"), "l·l");
        assert_eq!(normalize_hashtag("zero\u{200c}width"), "zero\u{200c}width");
    }

    #[test]
    fn js_parse_int_is_lenient() {
        assert_eq!(js_parse_int("42"), Some(42));
        assert_eq!(js_parse_int("  42  "), Some(42));
        assert_eq!(js_parse_int("42abc"), Some(42));
        assert_eq!(js_parse_int("-7"), Some(-7));
        assert_eq!(js_parse_int("+7"), Some(7));
        assert_eq!(js_parse_int("3.9"), Some(3));
        assert_eq!(js_parse_int("abc"), None);
        assert_eq!(js_parse_int(""), None);
        assert_eq!(js_parse_int("-"), None);
        assert_eq!(js_parse_int("\u{feff}42"), Some(42));
        assert_eq!(js_parse_int("\u{00a0}42"), Some(42));
        assert_eq!(js_parse_int("\u{0085}42"), None);
        assert_eq!(js_parse_int("-9223372036854775808"), Some(i64::MIN));
        assert_eq!(js_parse_int("9223372036854775807"), Some(i64::MAX));
        assert_eq!(js_parse_int("9223372036854775808"), None);
    }

    #[test]
    fn parse_int_from_env_value_falls_back() {
        assert_eq!(parse_int_from_env_value(None, 6379, "REDIS_PORT"), Ok(6379));
        assert_eq!(
            parse_int_from_env_value(Some(""), 6379, "REDIS_PORT"),
            Ok(6379)
        );
        assert_eq!(
            parse_int_from_env_value(Some("1234"), 6379, "REDIS_PORT"),
            Ok(1234)
        );
        assert_eq!(
            parse_int_from_env_value(Some("nope"), 6379, "REDIS_PORT"),
            Err("Invalid REDIS_PORT environment variable: nope".to_string())
        );
    }
}
