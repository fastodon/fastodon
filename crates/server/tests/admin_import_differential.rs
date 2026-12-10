use mastodon::models::admin_import::{self, Field};
use mastodon::vendor::ruby_csv::{self, Options};
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/admin_import.json")).expect("valid JSON")
}

fn field_to_json(field: &Field) -> Value {
    match field {
        Field::Text(value) | Field::Symbol(value) => {
            value.clone().map_or(Value::Null, Value::String)
        }
        Field::Boolean(value) => value.map_or(Value::Null, Value::Bool),
    }
}

#[test]
fn the_csv_reader_and_import_match_ruby() {
    let document = document();
    assert_eq!(
        admin_import::ROWS_PROCESSING_LIMIT as i64,
        document["rows_processing_limit"].as_i64().expect("limit")
    );

    let cases = document["cases"].as_array().expect("cases");
    assert!(cases.len() >= 19, "corpus shrank: {}", cases.len());

    for case in cases {
        let source = case["source"].as_str().expect("source");
        let raw = &case["raw"];

        match ruby_csv::parse(source, Options::default()) {
            Ok(rows) => {
                let got = Value::Array(
                    rows.into_iter()
                        .map(|row| Value::Array(row.into_iter().map(Value::String).collect()))
                        .collect(),
                );
                assert_eq!(got, raw["rows"], "raw parse of {source:?}");
            }
            Err(error) => {
                assert_eq!(
                    Value::String(error.message),
                    raw["error"],
                    "raw parse error of {source:?}"
                );
            }
        }

        let import = &case["import"];
        match admin_import::csv_rows(source) {
            Ok(rows) => {
                let table = admin_import::read(source).expect("headers");
                assert_eq!(
                    table.headers.map_or(Value::Null, |headers| Value::Array(
                        headers.into_iter().map(Value::String).collect()
                    )),
                    import["headers"],
                    "headers of {source:?}"
                );
                let got = Value::Array(
                    rows.iter()
                        .map(|row| {
                            Value::Array(
                                row.iter()
                                    .map(|(header, field)| {
                                        Value::Array(vec![
                                            header.clone().map_or(Value::Null, Value::String),
                                            field_to_json(field),
                                        ])
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                );
                assert_eq!(got, import["rows"], "import rows of {source:?}");
                assert_eq!(
                    admin_import::csv_row_count(source).expect("count") as i64,
                    import["count"].as_i64().expect("count"),
                    "row count of {source:?}"
                );
            }
            Err(error) => {
                assert_eq!(
                    Value::String(error.message),
                    import["error"],
                    "import error of {source:?}"
                );
            }
        }
    }
}

#[test]
fn an_empty_upload_validates_instead_of_raising() {
    assert_eq!(
        admin_import::validate(None)
            .iter()
            .map(admin_import::Error::message)
            .collect::<Vec<_>>(),
        ["Data can't be blank"]
    );
    assert!(admin_import::validate(Some("")).is_empty());
    assert!(admin_import::validate(Some("\n\n")).is_empty());
    assert!(admin_import::validate(Some("#domain\na.example\n")).is_empty());
    assert_eq!(
        admin_import::validate(Some("#domain\n\"unclosed\n"))
            .iter()
            .map(admin_import::Error::message)
            .collect::<Vec<_>>(),
        ["Data Invalid CSV file. Error: Unclosed quoted field in line 2."]
    );
}
