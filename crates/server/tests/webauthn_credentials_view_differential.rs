use chrono::NaiveDate;
use mastodon::app::views::settings::two_factor_authentication::webauthn_credentials::{
    index::{self as index_view, Credential, Index},
    new::{self as new_view, New},
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/webauthn_credentials.json")).unwrap()
}

#[test]
fn webauthn_credential_views_match_haml() {
    let expected = fixture();
    let credentials = [
        Credential {
            nickname: "USB & Key",
            created_at: NaiveDate::from_ymd_opt(2026, 8, 9)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
            delete_link: "<a data-confirm=\"Are you sure you want to delete this security key?\" class=\"table-action-link\" rel=\"nofollow\" data-method=\"delete\" href=\"/settings/security_keys/41\"><svg class=\"icon material-delete\"></svg> Delete</a>",
        },
        Credential {
            nickname: "Phone",
            created_at: NaiveDate::from_ymd_opt(2025, 1, 2)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
            delete_link: "<a data-confirm=\"Are you sure you want to delete this security key?\" class=\"table-action-link\" rel=\"nofollow\" data-method=\"delete\" href=\"/settings/security_keys/42\"><svg class=\"icon material-delete\"></svg> Delete</a>",
        },
    ];
    assert_eq!(
        index_view::render(&Index {
            locale: "en",
            credentials: &credentials,
            new_path: "/settings/security_keys/new",
        }),
        expected["index"]["body"]
    );
    assert_eq!(
        index_view::page_title("en"),
        expected["index"]["page_title"]
    );
    assert_eq!(
        new_view::render(&New {
            locale: "en",
            action_path: "/settings/security_keys",
            authenticity_token: None,
            script_tag: "<script src=\"/packs/two_factor_authentication.ts\"></script>",
        }),
        expected["new"]["body"]
    );
    assert_eq!(new_view::page_title("en"), expected["new"]["page_title"]);
}
