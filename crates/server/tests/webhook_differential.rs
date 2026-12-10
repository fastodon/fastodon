use crate::support::corpus::unescape_lenient;
use mastodon::models::user_role::Privilege;
use mastodon::models::webhook;
use std::collections::HashSet;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape_lenient)
        .into_iter()
        .skip(1)
        .collect()
}

fn list(cell: &str) -> Vec<String> {
    if cell.is_empty() {
        Vec::new()
    } else {
        cell.split('|').map(str::to_owned).collect()
    }
}

fn refs(values: &[String]) -> Vec<&str> {
    values.iter().map(String::as_str).collect()
}

#[test]
fn the_constants_match_ruby() {
    let get = |key: &str| {
        rows("webhook_constants.tsv")
            .into_iter()
            .find(|row| row[0] == key)
            .unwrap_or_else(|| panic!("no {key}"))[1]
            .clone()
    };
    assert_eq!(get("events"), webhook::EVENTS.join(","));
    assert_eq!(
        get("secret_length_min"),
        webhook::SECRET_LENGTH_MIN.to_string()
    );
    assert_eq!(get("secret_size"), webhook::SECRET_SIZE.to_string());
}

#[test]
fn permission_for_event_matches_ruby() {
    for row in rows("webhook_permission_for_event.tsv") {
        let expected = match row[1].as_str() {
            "<nil>" => None,
            other => Some(other.to_owned()),
        };
        let actual = webhook::permission_for_event(&row[0]).map(|p| p.name().to_owned());
        assert_eq!(actual, expected, "permission_for_event({:?})", row[0]);
    }
}

#[test]
fn events_normalization_invalidity_and_required_permissions_match_ruby() {
    for row in rows("webhook_events.tsv") {
        let input = list(&row[0]);
        let normalized = webhook::normalize_events(&refs(&input));
        assert_eq!(normalized, list(&row[1]), "normalize {:?}", row[0]);

        let norm_refs = refs(&normalized);
        assert_eq!(
            webhook::invalid_events(&norm_refs),
            row[2] == "true",
            "invalid_events {:?}",
            row[1]
        );

        let required: Vec<String> = webhook::required_permissions(&norm_refs)
            .iter()
            .map(|permission| permission.map_or("<nil>".to_owned(), |p| p.name().to_owned()))
            .collect();
        assert_eq!(
            required.join("|"),
            row[3],
            "required_permissions {:?}",
            row[1]
        );
    }
}

#[test]
fn validate_permissions_matches_ruby_and_fails_closed_where_it_raises() {
    for row in rows("webhook_validate_permissions.tsv") {
        let events = list(&row[0]);
        let allowed: HashSet<String> = list(&row[1]).into_iter().collect();
        let can = |privilege: Privilege| allowed.contains(privilege.name());

        let port = webhook::lacks_required_permissions(&refs(&events), can);

        match row[2].as_str() {
            "!ERROR:ArgumentError" => assert!(
                port,
                "{:?}: upstream RAISES, port must fail closed (true)",
                row[0]
            ),
            "true" => assert!(port, "lacks {:?}", row[0]),
            "false" => assert!(!port, "does not lack {:?}", row[0]),
            other => panic!("unexpected lacks cell {other:?}"),
        }
    }
}

#[test]
fn template_parseability_matches_parslet() {
    for row in rows("webhook_template.tsv") {
        let expected = row[1] == "true";
        assert_eq!(
            webhook::template_parses(&row[0]),
            expected,
            "template_parses({:?})",
            row[0]
        );
    }
}
