use mastodon::app::views::oauth::authorizations::{self as view, New, Scope};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/oauth_authorization.json")).unwrap()
}

#[test]
fn authorization_new_view_matches_haml() {
    let expected = &fixture()["new"];
    let scopes = [
        Scope {
            title: "Accounts",
            access: "Read and write access",
        },
        Scope {
            title: "Posts",
            access: "Read-only access",
        },
    ];
    let rendered = view::render(&New {
        locale: "en",
        client_name: "Calendar & Notes",
        client_id: "client-uid",
        redirect_uri: "https://client.example/callback",
        code_challenge: Some("challenge"),
        code_challenge_method: Some("S256"),
        state: Some("state-value"),
        response_type: "code",
        scope: "read read:accounts",
        scopes: &scopes,
        assets: crate::support::views::assets(),
        action_path: "/oauth/authorize",
        authenticity_token: None,
    });
    assert_eq!(rendered, expected["body"]);
    assert_eq!(view::page_title("en"), expected["page_title"]);
}

#[test]
fn the_require_reauth_view_matches_haml() {
    let expected = &fixture()["require_reauth"];
    assert_eq!(
        view::render_require_reauth(
            "en",
            expected["handle"].as_str().unwrap(),
            "/auth/sign_out?continue_to_stored_location=true",
        ),
        expected["body"]
    );
    assert_eq!(
        view::require_reauth_page_title("en"),
        expected["page_title"]
    );
}

#[test]
fn the_form_post_view_matches_doorkeepers_template() {
    let expected = &fixture()["form_post"];
    let fields: Vec<(&str, &str)> = expected["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| (pair[0].as_str().unwrap(), pair[1].as_str().unwrap()))
        .collect();
    assert_eq!(
        view::render_form_post(expected["redirect_uri"].as_str().unwrap(), &fields),
        expected["body"]
    );
    assert_eq!(expected["page_title"], "");
}

#[test]
fn the_form_post_page_allows_only_its_own_inline_script() {
    use mastodon::app::views::page::Rendered;
    let rendered = |policy: &str| Rendered {
        body: String::new(),
        content_security_policy: policy.to_owned(),
    };
    // The hash a browser computes for the script element's text.
    let hash = "'sha256-REiuz2C3A5uC2FnaA/Bwmk6rBibsXJd5ki7Aw3SnMXU='";
    assert_eq!(
        rendered("default-src 'none'; script-src 'self' https://cdn.example; style-src 'self'")
            .allowing_inline_script(view::FORM_POST_SCRIPT)
            .content_security_policy,
        format!(
            "default-src 'none'; script-src 'self' https://cdn.example {hash}; style-src 'self'"
        )
    );
    // Development's 'unsafe-inline' already runs it, and a hash would turn that off.
    let development = "script-src 'self' 'unsafe-inline' 'unsafe-eval'";
    assert_eq!(
        rendered(development)
            .allowing_inline_script(view::FORM_POST_SCRIPT)
            .content_security_policy,
        development
    );
}
