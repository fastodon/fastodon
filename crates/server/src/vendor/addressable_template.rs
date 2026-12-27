//! `Addressable::Template#expand` (addressable 2.10) with a mapping of one `String` variable,
//! as `FetchOEmbedService` expands a cached endpoint: `.expand(url: @url).to_s`.

use regex::Regex;

use crate::vendor::addressable_uri::{self, Uri};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// `InvalidTemplateError`: an unmatched brace, or an expression outside RFC 6570.
    InvalidTemplate,
    /// `InvalidTemplateOperatorError`: an expression with a reserved operator (`=,!@|`).
    InvalidTemplateOperator,
    /// `Addressable::URI.parse` rejected the expansion.
    Uri(addressable_uri::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::InvalidTemplate => f.write_str("Addressable::Template::InvalidTemplateError"),
            Error::InvalidTemplateOperator => {
                f.write_str("Addressable::Template::InvalidTemplateOperatorError")
            }
            Error::Uri(error) => write!(f, "Addressable::URI::InvalidURIError: {error:?}"),
        }
    }
}

impl std::error::Error for Error {}

const RESERVED_OPERATORS: &str = "=,!@|";

/// `VARSPEC`, with the variable name and the modifier as groups.
const VARSPEC: &str = r"((?:(?:[A-Za-z0-9_]|%[a-fA-F0-9]{2})+(?:\.?(?:[A-Za-z0-9_]|%[a-fA-F0-9]{2})+)*))(\*|:[1-9][0-9]{0,3})?";

/// `VALID_EXPRESSION`
static VALID_EXPRESSION_REGEX: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
    Regex::new(&format!(r"\A\{{[+#./;?&]?{VARSPEC}(?:,{VARSPEC})*\}}\z"))
        .expect("VALID_EXPRESSION is valid")
});

static VARSPEC_REGEX: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| Regex::new(&format!(r"\A{VARSPEC}\z")).expect("VARSPEC is valid"));

/// `TEMPLATE_TOKEN` (`/[^{}]+|\{[^}]*\}?|\}/`): literals and expressions in order.
fn tokens(template: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut rest = template;
    while let Some(first) = rest.chars().next() {
        let length = match first {
            '{' => rest.find('}').map_or(rest.len(), |close| close + 1),
            '}' => 1,
            _ => rest.find(['{', '}']).unwrap_or(rest.len()),
        };
        tokens.push(&rest[..length]);
        rest = &rest[length..];
    }
    tokens
}

/// `check_expressions`
fn check_expressions(tokens: &[&str]) -> Result<(), Error> {
    for token in tokens {
        if token.starts_with('}') {
            return Err(Error::InvalidTemplate);
        }
        if let Some(inner) = token.strip_prefix('{') {
            if !token.ends_with('}') {
                return Err(Error::InvalidTemplate);
            }
            if !VALID_EXPRESSION_REGEX.is_match(token) {
                if inner.starts_with(|c| RESERVED_OPERATORS.contains(c)) {
                    return Err(Error::InvalidTemplateOperator);
                }
                return Err(Error::InvalidTemplate);
            }
        }
    }
    Ok(())
}

/// `encode_component(literal, LITERAL_ENCODE)`: non-ASCII bytes are encoded.
fn encode_literal(literal: &str, out: &mut String) {
    for byte in literal.bytes() {
        if byte.is_ascii() {
            out.push(char::from(byte));
        } else {
            crate::vendor::hex::push_percent_upper(out, byte);
        }
    }
}

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

fn is_reserved(byte: u8) -> bool {
    matches!(
        byte,
        b':' | b'/'
            | b'?'
            | b'#'
            | b'['
            | b']'
            | b'@'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
    )
}

/// `encode_component(value, RESERVED_ENCODE)` when reserved characters are allowed, else
/// `encode_component(value, CharacterClasses::UNRESERVED)`.
fn encode_value(value: &str, allow_reserved: bool) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    for (index, &byte) in bytes.iter().enumerate() {
        let kept = if allow_reserved {
            // `RESERVED_ENCODE`: `/%(?![0-9A-Fa-f]{2})|[^%#{anything}]/`
            is_unreserved(byte)
                || is_reserved(byte)
                || (byte == b'%' && crate::vendor::addressable_uri::is_triplet(bytes, index))
        } else {
            is_unreserved(byte)
        };
        if kept {
            out.push(char::from(byte));
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

/// `prefix`: the first `length` characters, a triplet counting as one when reserved characters
/// are allowed (`PCT_ENCODED_OR_CHARACTER`).
fn prefix(value: &str, length: usize, allow_reserved: bool) -> &str {
    let bytes = value.as_bytes();
    let mut end = 0;
    for _ in 0..length {
        if end >= value.len() {
            break;
        }
        end += if allow_reserved && crate::vendor::addressable_uri::is_triplet(bytes, end) {
            3
        } else {
            value[end..].chars().next().map_or(1, char::len_utf8)
        };
    }
    &value[..end]
}

/// `normalize_value`: `UnicodeNormalization.normalize(value, :nfc)`, which keeps a run of more
/// than 30 combining marks as written.
fn normalize_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    crate::vendor::addressable_uri::unicode_nfc(value, &mut out);
    out
}

/// `transform_capture` for a valid expression and a mapping of `variable` to `value`.
fn transform_capture(expression: &str, variable: &str, value: &str) -> String {
    let body = &expression[1..expression.len() - 1];
    let (operator, varlist) = match body.chars().next() {
        Some(operator @ ('+' | '#' | '.' | '/' | ';' | '?' | '&')) => {
            (Some(operator), &body[operator.len_utf8()..])
        }
        _ => (None, body),
    };
    let allow_reserved = matches!(operator, Some('+' | '#'));
    let value = normalize_value(value);

    let values: Vec<(&str, String)> = varlist
        .split(',')
        .filter_map(|spec| {
            let captures = VARSPEC_REGEX.captures(spec)?;
            let name = captures
                .get(1)
                .expect("VARSPEC names the variable")
                .as_str();
            if name != variable {
                return None;
            }
            let transformed = match captures
                .get(2)
                .and_then(|modifier| modifier.as_str().strip_prefix(':'))
            {
                Some(length) => encode_value(
                    prefix(
                        &value,
                        length.parse().expect("1 to 4 digits"),
                        allow_reserved,
                    ),
                    allow_reserved,
                ),
                None => encode_value(&value, allow_reserved),
            };
            Some((name, transformed))
        })
        .collect();

    if values.is_empty() {
        return String::new();
    }

    // `join_values`
    match operator {
        Some(operator @ ('&' | '?')) => {
            let pairs: Vec<String> = values
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            format!("{operator}{}", pairs.join("&"))
        }
        Some(';') => values
            .iter()
            .map(|(name, value)| {
                if value.is_empty() {
                    format!(";{name}")
                } else {
                    format!(";{name}={value}")
                }
            })
            .collect(),
        _ => {
            let (leader, joiner) = match operator {
                Some('#') => ("#", ","),
                Some('.') => (".", "."),
                Some('/') => ("/", "/"),
                _ => ("", ","),
            };
            let joined: Vec<&str> = values.iter().map(|(_, value)| value.as_str()).collect();
            format!("{leader}{}", joined.join(joiner))
        }
    }
}

/// `encode_later_number_signs`: a `#` after the first is encoded.
fn encode_later_number_signs(uri: &str) -> String {
    match uri.find('#') {
        Some(start) => format!("{}{}", &uri[..=start], uri[start + 1..].replace('#', "%23")),
        None => uri.to_owned(),
    }
}

/// `Addressable::Template.new(template).expand(variable => value).to_s`
pub fn expand(template: &str, variable: &str, value: &str) -> Result<String, Error> {
    let tokens = tokens(template);
    check_expressions(&tokens)?;

    let mut result = String::with_capacity(template.len());
    for token in tokens {
        if token.starts_with('{') {
            result.push_str(&transform_capture(token, variable, value));
        } else {
            encode_literal(token, &mut result);
        }
    }

    Ok(Uri::parse_str(&encode_later_number_signs(&result))
        .map_err(Error::Uri)?
        .to_s())
}
