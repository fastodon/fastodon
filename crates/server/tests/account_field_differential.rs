use crate::support::corpus::{boolean, unescape_lenient};
use mastodon::models::account_field::{self, Field};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape_lenient)
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn the_constants_match_ruby() {
    let get = |key: &str| -> String {
        rows("account_field_constants.tsv")
            .into_iter()
            .find(|row| row[0] == key)
            .unwrap_or_else(|| panic!("no {key} row"))[1]
            .clone()
    };

    assert_eq!(
        get("max_characters_local"),
        account_field::MAX_CHARACTERS_LOCAL.to_string()
    );
    assert_eq!(
        get("max_characters_compat"),
        account_field::MAX_CHARACTERS_COMPAT.to_string()
    );
    assert_eq!(
        get("accepted_schemes"),
        account_field::ACCEPTED_SCHEMES.join(",")
    );
}

#[test]
fn field_verification_matches_ruby() {
    let mut checked = 0;

    for row in rows("account_field.tsv") {
        let [_value, locality, _verified_at, name, value_sanitized, verified, value_for_verification, verifiable, requires_verification] =
            <[String; 9]>::try_from(row.clone())
                .unwrap_or_else(|_| panic!("account_field.tsv: wrong column count in {row:?}"));

        let local = match locality.as_str() {
            "local" => true,
            "remote" => false,
            other => panic!("bad locality {other:?}"),
        };
        let verified = boolean(&verified);
        let verified_at = (_verified_at != "<nil>").then_some(_verified_at.as_str());

        let field = Field::try_from_attributes(local, &name, &row[0], verified_at)
            .expect("fixture timestamp parses");

        let context = format!("{locality} value={:?} verified_at={}", row[0], _verified_at);

        assert_eq!(field.value, value_sanitized, "value_sanitized: {context}");
        assert_eq!(field.is_verified(), verified, "verified: {context}");

        let vfv = match value_for_verification.as_str() {
            "<nil>" => None,
            other => Some(other.to_owned()),
        };
        assert_eq!(
            field.value_for_verification(),
            vfv,
            "value_for_verification: {context}"
        );

        assert_eq!(
            field.is_verifiable(),
            boolean(&verifiable),
            "verifiable: {context}"
        );
        assert_eq!(
            field.requires_verification(),
            boolean(&requires_verification),
            "requires_verification: {context}"
        );

        checked += 1;
    }

    assert!(
        checked > 100,
        "expected a substantial corpus, got {checked}"
    );
}

#[test]
fn verified_at_parsing_matches_ruby() {
    for row in rows("account_field_verified_at.tsv") {
        let input = (row[0] != "<nil>").then_some(row[0].as_str());
        let field = Field::try_from_attributes(true, "x", "y", input);

        if row[1] == "<error>" {
            assert!(field.is_none(), "input {:?} should fail", row[0]);
            assert!(!row[2].is_empty());
        } else {
            let output = field
                .unwrap()
                .verified_at
                .map(|value| value.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string());
            assert_eq!(
                output.as_deref(),
                (row[1] != "<nil>").then_some(row[1].as_str())
            );
        }
    }
}
