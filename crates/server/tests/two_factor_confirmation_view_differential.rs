use mastodon::app::views::settings::two_factor_authentication::confirmations::new::{
    self as view, New,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/two_factor_confirmation.json")).unwrap()
}

#[test]
fn confirmation_new_view_matches_haml_and_rqrcode() {
    let fixture = fixture();
    let uri =
        "otpauth://totp/example.com:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=example.com";
    let qrcode = mastodon::vendor::rqrcode::as_svg(uri).unwrap();
    for (name, oauth) in [("new", Some("true")), ("new_without_oauth", None)] {
        let expected = &fixture[name];
        let rendered = view::render(&New {
            locale: "en",
            secret: "JBSWY3DPEHPK3PXP",
            qrcode: &qrcode,
            oauth,
            action_path: "/settings/two_factor_authentication/confirmation",
            authenticity_token: None,
        });
        assert_eq!(rendered, expected["body"], "{name}");
        assert_eq!(view::page_title("en"), expected["page_title"], "{name}");
    }
}
