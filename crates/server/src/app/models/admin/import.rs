use crate::vendor::ruby_csv::{self, MalformedCsvError, Options};

pub const ROWS_PROCESSING_LIMIT: usize = 20_000;

pub const DOMAIN_HEADER: &str = "#domain";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    Text(Option<String>),
    Symbol(Option<String>),
    Boolean(Option<bool>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    DataBlank,
    OverRowsProcessingLimit(usize),
    InvalidCsvFile(String),
}

pub const MODEL_NAME: &str = "admin/import";

impl Error {
    pub fn entry(&self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::DataBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "data", "blank")
            }
            Self::OverRowsProcessingLimit(count) => {
                crate::app::lib::validation_error_formatter::Entry::key(
                    MODEL_NAME,
                    "data",
                    "imports.errors.over_rows_processing_limit",
                )
                .counting(*count as i64)
            }
            Self::InvalidCsvFile(message) => {
                crate::app::lib::validation_error_formatter::Entry::key(
                    MODEL_NAME,
                    "data",
                    "imports.errors.invalid_csv_file",
                )
                .with("error", message.clone())
            }
        }
    }

    pub fn message(&self) -> String {
        self.entry()
            .full_message(&crate::app::lib::validation_error_formatter::current_locale())
    }
}

pub fn convert(header: Option<&str>, field: Option<&str>) -> Field {
    match header.unwrap_or_default() {
        "#domain" => Field::Text(
            field.map(|value| crate::vendor::ruby_string::strip(&value.to_lowercase()).to_owned()),
        ),
        "#public_comment" => {
            Field::Text(field.map(|value| crate::vendor::ruby_string::strip(value).to_owned()))
        }
        "#severity" => Field::Symbol(
            field.map(|value| crate::vendor::ruby_string::strip(&value.to_lowercase()).to_owned()),
        ),
        "#reject_media" | "#reject_reports" | "#obfuscate" => Field::Boolean(
            crate::vendor::active_model::cast(field.map(str::to_lowercase).as_deref()),
        ),
        _ => Field::Text(field.map(str::to_owned)),
    }
}

pub fn read(source: &str) -> Result<ruby_csv::Table, MalformedCsvError> {
    let table = ruby_csv::parse_with_headers(source, Options::default(), None)?;
    if table
        .headers
        .as_ref()
        .and_then(|headers| headers.first())
        .map(String::as_str)
        == Some(DOMAIN_HEADER)
    {
        return Ok(table);
    }
    ruby_csv::parse_with_headers(
        source,
        Options::default(),
        Some(&[DOMAIN_HEADER.to_owned()]),
    )
}

pub type Row = Vec<(Option<String>, Field)>;

pub fn csv_rows(source: &str) -> Result<Vec<Row>, MalformedCsvError> {
    let table = read(source)?;
    let headers = table.headers.clone().unwrap_or_default();
    Ok(table
        .rows
        .iter()
        .take(ROWS_PROCESSING_LIMIT + 1)
        .map(|row| {
            ruby_csv::row_to_pairs(&headers, row)
                .into_iter()
                .map(|(header, value)| {
                    let converted = convert(header.as_deref(), value.as_deref());
                    (header, converted)
                })
                .collect()
        })
        .collect())
}

pub fn csv_row_count(source: &str) -> Result<usize, MalformedCsvError> {
    let table = read(source)?;
    Ok(table.rows.len().min(ROWS_PROCESSING_LIMIT + 2))
}

pub fn validate(source: Option<&str>) -> Vec<Error> {
    let Some(source) = source else {
        return vec![Error::DataBlank];
    };
    match csv_row_count(source) {
        Ok(count) if count > ROWS_PROCESSING_LIMIT => {
            vec![Error::OverRowsProcessingLimit(ROWS_PROCESSING_LIMIT)]
        }
        Ok(_) => Vec::new(),
        Err(error) => vec![Error::InvalidCsvFile(error.message)],
    }
}
