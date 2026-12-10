use std::collections::HashMap;

use mastodon::app::views::auth::registrations::status::{self, Standing, Status};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_status.json")).expect("fixture parses")
}

const CONFIRMATION_LINK: &str =
    "<a href=\"/auth/confirmation/new\">Didn&#39;t receive a confirmation link?</a>";
const CANCEL_LINK: &str = "<a href=\"/settings/migration\">Cancel redirect</a>";
const STRIKES_LINK: &str =
    "<a href=\"/disputes/strikes\">View past strikes against your account</a>";

fn base<'a>() -> Status<'a> {
    Status {
        locale: "en",
        confirmed: true,
        approved: true,
        moved_to_acct: None,
        standing: Standing::Functional,
        confirmation_link: CONFIRMATION_LINK,
        cancel_migration_link: CANCEL_LINK,
        view_strikes_link: STRIKES_LINK,
        has_strikes: false,
        warnings: &[],
    }
}

#[test]
fn the_account_status_partial_matches_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(status::render(&base()), cases["functional"]);
    assert_eq!(
        status::render(&Status {
            confirmed: false,
            ..base()
        }),
        cases["unconfirmed"]
    );
    assert_eq!(
        status::render(&Status {
            approved: false,
            ..base()
        }),
        cases["pending"]
    );
    assert_eq!(
        status::render(&Status {
            moved_to_acct: Some("alice@other.example"),
            ..base()
        }),
        cases["moved"]
    );
    assert_eq!(
        status::render(&Status {
            standing: Standing::Suspended,
            ..base()
        }),
        cases["suspended"]
    );
    assert_eq!(
        status::render(&Status {
            standing: Standing::Disabled,
            ..base()
        }),
        cases["disabled"]
    );
    assert_eq!(
        status::render(&Status {
            standing: Standing::Silenced,
            ..base()
        }),
        cases["silenced"]
    );
    assert_eq!(
        status::render(&Status {
            has_strikes: true,
            ..base()
        }),
        cases["with_strikes"]
    );
}
