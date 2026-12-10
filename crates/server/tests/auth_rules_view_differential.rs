use std::collections::HashMap;

use mastodon::app::controllers::oauth::authorizations_controller::access_denied_redirect_uri;
use mastodon::app::views::auth::registrations::rules::{self, Rules};
use mastodon::app::views::auth::rule_translations::rule_translation::{self, RuleTranslation};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_rules.json")).expect("fixture parses")
}

const CARD: &str = "<div class=\"card-stub\">alice</div>\n";

fn rule_rows() -> Vec<String> {
    [("Be nice", None), ("No spam", Some("Really no spam"))]
        .into_iter()
        .map(|(text, hint)| {
            rule_translation::render(&RuleTranslation {
                locale: "en",
                text,
                hint,
                assets: crate::support::views::assets_without_role(),
            })
        })
        .collect()
}

#[test]
fn the_rules_page_matches_the_haml_oracle() {
    let cases = oracle();
    let rows = rule_rows();

    let base = Rules {
        locale: "en",
        url: "/auth/setup/acceptance",
        domain: "example.test",
        invited_by_card: None,
        invite_code: None,
        accept_token: "accept-token",
        root_path: "/",
        cancel_url: None,
        approved_registrations: false,
        assets: crate::support::views::assets_without_role(),
        rules: &rows,
    };

    assert_eq!(rules::render(&base), cases["rules"]);
    assert_eq!(
        rules::render(&Rules {
            invite_code: Some("INVITE1"),
            ..base
        }),
        cases["rules_invite_code"]
    );
    assert_eq!(
        rules::render(&Rules {
            invited_by_card: Some(CARD),
            invite_code: Some("INVITE1"),
            ..base
        }),
        cases["rules_invited"]
    );
    assert_eq!(rules::render(&base), cases["rules_invite_no_autofollow"]);

    // Within an authorization flow: "Cancel" leads back to the client with `access_denied`.
    for (case, state) in [
        ("rules_authorization_flow", Some("a b&c")),
        ("rules_authorization_flow_stateless", None),
    ] {
        let cancel = access_denied_redirect_uri("https://app.example/callback?x=1", state, "en")
            .expect("a URL with a query");
        assert_eq!(
            rules::render(&Rules {
                cancel_url: Some(&cancel),
                ..base
            }),
            cases[case],
            "{case}"
        );
    }
    // Without a valid pre-authorization the page keeps "Back".
    assert_eq!(
        rules::render(&base),
        cases["rules_authorization_flow_without_client"]
    );
}
