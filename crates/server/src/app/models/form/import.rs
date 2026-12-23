use crate::vendor::i18n::interpolate;
use serde_json::{Map, Value};

use crate::models::bulk_import::ImportType;
use crate::vendor::ruby_csv;

pub const FILE_SIZE_LIMIT: usize = 20 * 1_048_576;

pub const ROWS_PROCESSING_LIMIT: usize = 20_000;

pub const MODES: [&str; 2] = ["merge", "overwrite"];

pub fn expected_headers(import_type: ImportType) -> &'static [&'static str] {
    match import_type {
        ImportType::Following => &[
            "Account address",
            "Show boosts",
            "Notify on new posts",
            "Languages",
        ],
        ImportType::Blocking => &["Account address"],
        ImportType::Muting => &["Account address", "Hide notifications"],
        ImportType::DomainBlocking => &["#domain"],
        ImportType::Bookmarks => &["#uri"],
        ImportType::Lists => &["List name", "Account address"],
        ImportType::CustomFilters => &[],
    }
}

pub const KNOWN_FIRST_HEADERS: [&str; 4] = ["Account address", "#domain", "#uri", "List name"];

pub fn attribute_for_header(header: &str) -> Option<&'static str> {
    match header {
        "Account address" => Some("acct"),
        "Show boosts" => Some("show_reblogs"),
        "Notify on new posts" => Some("notify"),
        "Languages" => Some("languages"),
        "Hide notifications" => Some("hide_notifications"),
        "#domain" => Some("domain"),
        "#uri" => Some("uri"),
        "List name" => Some("list_name"),
        _ => None,
    }
}

pub fn default_csv_headers(import_type: ImportType) -> &'static [&'static str] {
    match import_type {
        ImportType::Following | ImportType::Blocking | ImportType::Muting => &["Account address"],
        ImportType::DomainBlocking => &["#domain"],
        ImportType::Bookmarks => &["#uri"],
        ImportType::Lists => &["List name", "Account address"],
        ImportType::CustomFilters => &[],
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TypeBlank,
    DataBlank,
    TooLarge(String),
    InvalidCsv(String),
    InvalidJson(String),
    Empty(String),
    IncompatibleType(String),
    OverRowsLimit(String),
    FollowLimitReached(String),
}

impl Error {
    pub fn attribute(&self) -> &'static str {
        match self {
            Self::TypeBlank => "type",
            _ => "data",
        }
    }

    pub fn message(&self, blank: &str) -> String {
        match self {
            Self::TypeBlank | Self::DataBlank => blank.to_owned(),
            Self::TooLarge(message)
            | Self::InvalidCsv(message)
            | Self::InvalidJson(message)
            | Self::Empty(message)
            | Self::IncompatibleType(message)
            | Self::OverRowsLimit(message)
            | Self::FollowLimitReached(message) => message.clone(),
        }
    }
}

pub struct Messages<'a> {
    pub too_large: &'a str,
    pub invalid_csv_file: &'a str,
    pub invalid_json_file: &'a str,
    pub empty: &'a str,
    pub incompatible_type: &'a str,
    pub over_rows_processing_limit: &'a str,
    pub no_data: &'a str,
    pub follow_limit_reached: &'a str,
}

pub struct Upload<'a> {
    pub original_filename: &'a str,
    pub content_type: &'a str,
    pub bytes: &'a [u8],
}

pub fn is_json(upload: &Upload<'_>) -> bool {
    upload.content_type == "application/json"
}

fn converter(header: Option<&str>, field: Option<&str>) -> Option<Value> {
    match header {
        Some("Show boosts") | Some("Notify on new posts") | Some("Hide notifications") => {
            // `ActiveModel::Type::Boolean.new.cast`: a blank field is nil, which keeps the
            // default (boosts shown, notifications hidden), not false.
            let lowered = field.map(str::to_lowercase);
            Some(
                crate::vendor::active_model::cast(lowered.as_deref())
                    .map_or(Value::Null, Value::Bool),
            )
        }
        Some("Languages") => {
            // `field&.split(',')&.map(&:strip)&.presence`: Ruby's split drops the trailing empty
            // fields, so an empty column is no languages, not one blank language.
            let values: Vec<Value> = field
                .map(|value| {
                    let mut parts: Vec<&str> = value.split(',').collect();
                    while parts.last() == Some(&"") {
                        parts.pop();
                    }
                    parts
                        .into_iter()
                        .map(|part| {
                            Value::String(crate::vendor::ruby_string::strip(part).to_owned())
                        })
                        .collect()
                })
                .unwrap_or_default();
            if values.is_empty() {
                Some(Value::Null)
            } else {
                Some(Value::Array(values))
            }
        }
        Some("Account address") => field.map(|value| {
            let trimmed = value.trim();
            Value::String(trimmed.strip_prefix('@').unwrap_or(trimmed).to_owned())
        }),
        Some("#domain") => field.map(|value| Value::String(value.trim().to_lowercase())),
        Some("#uri") | Some("List name") => {
            field.map(|value| Value::String(value.trim().to_owned()))
        }
        _ => field.map(|value| Value::String(value.to_owned())),
    }
}

pub struct Parsed {
    pub headers: Vec<String>,
    pub rows: Vec<Value>,
    pub row_count: usize,
}

pub fn parse_csv(upload: &Upload<'_>, import_type: ImportType) -> Result<Parsed, Error> {
    let source = String::from_utf8_lossy(upload.bytes).into_owned();
    let options = ruby_csv::Options { skip_blanks: true };

    let table = ruby_csv::parse_with_headers(&source, options, None)
        .map_err(|error| Error::InvalidCsv(error.message.clone()))?;
    let Some(headers) = table.headers.clone() else {
        return Err(Error::Empty(String::new()));
    };

    let forced = !headers
        .first()
        .is_some_and(|first| KNOWN_FIRST_HEADERS.contains(&first.as_str()));
    let table = if forced {
        let defaults: Vec<String> = default_csv_headers(import_type)
            .iter()
            .map(|header| (*header).to_owned())
            .collect();
        ruby_csv::parse_with_headers(&source, options, Some(&defaults))
            .map_err(|error| Error::InvalidCsv(error.message.clone()))?
    } else {
        table
    };

    let headers = table.headers.clone().unwrap_or_default();
    let permitted = expected_headers(import_type);
    let mut rows = Vec::new();
    for row in table.rows.iter().take(ROWS_PROCESSING_LIMIT + 1) {
        let mut object = Map::new();
        for (header, field) in ruby_csv::row_to_pairs(&headers, row) {
            let Some(header) = header else { continue };
            if !permitted.contains(&header.as_str()) {
                continue;
            }
            let Some(attribute) = attribute_for_header(&header) else {
                continue;
            };
            if let Some(value) = converter(Some(&header), field.as_deref()) {
                object.insert(attribute.to_owned(), value);
            }
        }
        rows.push(Value::Object(object));
    }

    Ok(Parsed {
        headers,
        row_count: table.rows.len(),
        rows,
    })
}

pub fn guessed_type(headers: &[String], filename: &str) -> Option<ImportType> {
    let has = |header: &str| headers.iter().any(|value| value == header);
    let starts = |prefix: &str| filename.starts_with(prefix);

    if has("Hide notifications") || starts("mutes") || starts("muted_accounts") {
        Some(ImportType::Muting)
    } else if has("Show boosts")
        || has("Notify on new posts")
        || has("Languages")
        || starts("follows")
        || starts("following_accounts")
    {
        Some(ImportType::Following)
    } else if starts("blocks") || starts("blocked_accounts") {
        Some(ImportType::Blocking)
    } else if starts("domain_blocks") || starts("blocked_domains") {
        Some(ImportType::DomainBlocking)
    } else if starts("bookmarks") {
        Some(ImportType::Bookmarks)
    } else if starts("lists") {
        Some(ImportType::Lists)
    } else {
        None
    }
}

pub fn guessed_type_json(document: &Value) -> Option<ImportType> {
    document
        .as_object()
        .filter(|object| object.contains_key("custom_filters"))
        .map(|_| ImportType::CustomFilters)
}

pub struct Limits {
    pub follow_limit: i64,
    pub following_count: i64,
}

pub fn validate_csv(
    import_type: ImportType,
    headers: &[String],
    row_count: usize,
    overwrite: bool,
    limits: &Limits,
    messages: &Messages<'_>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    let defaults = default_csv_headers(import_type);
    if !defaults
        .iter()
        .all(|header| headers.iter().any(|value| value == header))
    {
        errors.push(Error::IncompatibleType(
            messages.incompatible_type.to_owned(),
        ));
        return errors;
    }

    if row_count > ROWS_PROCESSING_LIMIT {
        errors.push(Error::OverRowsLimit(interpolate(
            messages.over_rows_processing_limit,
            &[("count", &ROWS_PROCESSING_LIMIT.to_string())],
        )));
    }

    if import_type == ImportType::Following {
        let mut limit = limits.follow_limit;
        if !overwrite {
            limit -= limits.following_count;
        }
        if row_count as i64 > limit {
            errors.push(Error::FollowLimitReached(interpolate(
                messages.follow_limit_reached,
                &[("limit", &limits.follow_limit.to_string())],
            )));
        }
    }

    errors
}

pub fn validate_json(row_count: usize, messages: &Messages<'_>) -> Option<Error> {
    if row_count == 0 {
        Some(Error::Empty(messages.no_data.to_owned()))
    } else {
        (row_count > ROWS_PROCESSING_LIMIT).then(|| {
            Error::OverRowsLimit(interpolate(
                messages.over_rows_processing_limit,
                &[("count", &ROWS_PROCESSING_LIMIT.to_string())],
            ))
        })
    }
}

pub fn validate_size(size: usize, messages: &Messages<'_>) -> Option<Error> {
    (size > FILE_SIZE_LIMIT).then(|| Error::TooLarge(messages.too_large.to_owned()))
}

pub fn mode_is_overwrite(mode: Option<&str>) -> bool {
    mode == Some("overwrite")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty Languages column is no language filter; Rust's split would make it one blank
    /// language, which hides every post of the followed account. A blank or missing boolean is
    /// nil, not false.
    #[test]
    fn blank_fields_are_converted_as_ruby_does() {
        let csv = b"Account address,Show boosts,Notify on new posts,Languages\n\
                    a@example.com,true,false,\n\
                    b@example.com,true,false,\"en, fr,\"\n\
                    c@example.com,,FALSE\n";
        let parsed = parse_csv(
            &Upload {
                original_filename: "following.csv",
                content_type: "text/csv",
                bytes: csv,
            },
            ImportType::Following,
        )
        .unwrap();
        assert_eq!(parsed.rows[0]["languages"], Value::Null);
        assert_eq!(parsed.rows[1]["languages"], serde_json::json!(["en", "fr"]));
        assert_eq!(parsed.rows[2]["show_reblogs"], Value::Null);
        assert_eq!(parsed.rows[2]["notify"], Value::Bool(false));
    }
}
