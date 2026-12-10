use crate::support::corpus::unhex_text;
use mastodon::vendor::addressable_uri::{Components, Uri};
use mastodon::vendor::idna2003;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

/// A cell of `addressable_idna.tsv`: hex text, or the error upstream raised.
fn cell(value: Result<String, &str>) -> String {
    match value {
        Ok(text) => text.bytes().map(|byte| format!("{byte:02x}")).collect(),
        Err(error) => error.to_owned(),
    }
}

#[test]
fn idna_matches_addressable_native() {
    let rows = crate::support::corpus::tsv_commented(&format!("{FIXTURES}addressable_idna.tsv"));
    assert!(
        rows.len() > 120,
        "fixture looks truncated: {} cases",
        rows.len()
    );

    let mut divergences = Vec::new();
    for row in &rows {
        let input = unhex_text(&row[0]);
        let ascii = idna2003::to_ascii(&input).map_err(|_| "E_IDNA");
        let host = Uri::new(Components {
            host: Some(input.clone()),
            ..Components::default()
        })
        .map(|uri| uri.normalized_host().unwrap_or_default())
        .map_err(|_| "E_INVALID_URI");
        let round_trip = ascii.clone().map(|ascii| idna2003::to_unicode(&ascii));
        let actual = [
            cell(ascii),
            cell(host),
            cell(Ok(idna2003::to_unicode(&input))),
            cell(round_trip),
        ];

        for (index, (actual, expected)) in actual.iter().zip(&row[1..]).enumerate() {
            if actual != expected {
                divergences.push(format!(
                    "{input:?} column {} => {actual} but Ruby says {expected}",
                    index + 1
                ));
            }
        }
    }

    assert!(
        divergences.is_empty(),
        "{} divergences over {} domains:\n{}",
        divergences.len(),
        rows.len(),
        divergences.join("\n")
    );
}
