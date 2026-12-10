use mastodon::support::email_configuration::{convert_smtp_settings, EnableStarttls};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn optional(cell: &str) -> Option<&str> {
    match cell {
        "<nil>" => None,
        "<empty>" => Some(""),
        other => Some(other),
    }
}

fn starttls_token(value: EnableStarttls) -> &'static str {
    match value {
        EnableStarttls::Always => "always",
        EnableStarttls::Auto => "auto",
        EnableStarttls::False => "false",
        EnableStarttls::Unset => "nil",
    }
}

#[test]
fn convert_smtp_settings_matches_ruby() {
    let corpus = rows("email_configuration.tsv");
    assert_eq!(corpus.len(), 432, "corpus size drifted — regenerate");

    for row in &corpus {
        let enable_starttls = optional(&row[0]);
        let enable_starttls_auto = row[1] == "true";
        let tls = row[2] == "true";
        let ssl = row[3] == "true";
        let authentication = optional(&row[4]);

        let expected_starttls = row[5].as_str();
        let expected_auth = optional(&row[6]);

        let result = convert_smtp_settings(
            enable_starttls,
            enable_starttls_auto,
            tls,
            ssl,
            authentication,
        );

        assert_eq!(
            starttls_token(result.enable_starttls),
            expected_starttls,
            "enable_starttls for {row:?}",
        );
        assert_eq!(
            result.authentication.as_deref(),
            expected_auth,
            "authentication for {row:?}",
        );
    }
}
