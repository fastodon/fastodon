use serde_json::Value;

use mastodon::vendor::rdf::literal::{datatype_lexical_form_valid, language_tag_valid};
use mastodon::vendor::rdf::normalize::{dump, DumpError};
use mastodon::vendor::rdf::term::{Statement, Term};

fn fixture() -> Value {
    let path = format!(
        "{}/tests/fixtures/rdf_literal_validity.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing fixture {path}"));
    serde_json::from_str(&text).expect("fixture parses")
}

#[test]
fn typed_lexical_forms_match_rdf_literal() {
    let fixture = fixture();
    let rows = fixture["typed"].as_array().expect("typed rows");
    assert!(rows.len() > 60, "corpus shrank: {} rows", rows.len());

    for row in rows {
        let datatype = row["datatype"].as_str().expect("datatype");
        let value = row["value"].as_str().expect("value");
        let expected = row["valid"].as_bool().expect("valid");
        assert_eq!(
            datatype_lexical_form_valid(datatype, value),
            expected,
            "{datatype} with {value:?}"
        );
    }
}

#[test]
fn language_tags_match_bcp47() {
    let fixture = fixture();
    let rows = fixture["languages"].as_array().expect("language rows");
    assert!(rows.len() > 20, "corpus shrank: {} rows", rows.len());

    assert!(rows.iter().any(|row| row["valid"] == Value::Bool(true)));
    assert!(rows.iter().any(|row| row["valid"] == Value::Bool(false)));

    for row in rows {
        let tag = row["language"].as_str().expect("language");
        let expected = row["valid"].as_bool().expect("valid");
        assert_eq!(language_tag_valid(tag), expected, "language {tag:?}");
    }
}

#[test]
fn dump_rejects_what_the_writer_rejects() {
    let fixture = fixture();
    let rows = fixture["dump"].as_object().expect("dump rows");

    let integer = "http://www.w3.org/2001/XMLSchema#integer";
    let cases: [(&str, Term); 4] = [
        (
            "valid",
            Term::Literal {
                value: "1".to_owned(),
                datatype: Some(integer.to_owned()),
                language: None,
            },
        ),
        (
            "lexically_invalid",
            Term::Literal {
                value: "x".to_owned(),
                datatype: Some(integer.to_owned()),
                language: None,
            },
        ),
        (
            "bad_language",
            Term::Literal {
                value: "x".to_owned(),
                datatype: None,
                language: Some("en-verylongsubtag".to_owned()),
            },
        ),
        (
            "unknown_datatype",
            Term::Literal {
                value: "x".to_owned(),
                datatype: Some("http://example.com/unknown".to_owned()),
                language: None,
            },
        ),
    ];

    for (name, object) in cases {
        let statement = Statement::new(
            Term::iri("https://a.example/1"),
            Term::iri("https://a.example/p"),
            object,
            None,
        );
        let row = &rows[name];
        match row.get("ok") {
            Some(Value::String(expected)) => {
                let actual = dump(&[statement]).unwrap_or_else(|error| panic!("{name}: {error:?}"));
                assert_eq!(&actual, expected, "dump {name}");
            }
            _ => {
                assert_eq!(
                    row["error"].as_str(),
                    Some("WriterError"),
                    "{name} should be a WriterError upstream"
                );
                let error = dump(&[statement]).expect_err("should reject");
                assert!(
                    matches!(error, DumpError::WriterError(_)),
                    "{name}: {error:?}"
                );
            }
        }
    }
}
