use chrono::NaiveDate;
use mastodon::app::views::oauth::authorized_applications::{
    self as view, Application, Index, Scope,
};
use std::collections::HashMap;

#[derive(serde::Deserialize)]
struct Fixture {
    body: String,
    page_title: String,
}

fn fixtures() -> HashMap<String, Fixture> {
    serde_json::from_str(include_str!("fixtures/oauth_authorized_applications.json")).unwrap()
}

fn body(revoke: bool) -> String {
    let accounts = [Scope {
        title: "Accounts",
        access: "Read and write access",
    }];
    let all = [Scope {
        title: "Full access to your Mastodon account",
        access: "Read-only access",
    }];
    let revoke_link = "<a data-confirm=\"Are you sure?\" class=\"table-action-link\" rel=\"nofollow\" data-method=\"delete\" href=\"/oauth/authorized_applications/1\"><svg role=\"img\" class=\"icon material-close\"></svg> Revoke</a>";
    let applications = [
        Application {
            id: 1,
            name: "Calendar & Notes",
            website: Some("https://app.example"),
            superapp: false,
            last_used_at: NaiveDate::from_ymd_opt(2025, 5, 6),
            authorized_at: NaiveDate::from_ymd_opt(2025, 1, 2),
            revoke_link: revoke.then_some(revoke_link),
            scopes: &accounts,
        },
        Application {
            id: 2,
            name: "Mastodon",
            website: None,
            superapp: true,
            last_used_at: None,
            authorized_at: NaiveDate::from_ymd_opt(2024, 3, 4),
            revoke_link: None,
            scopes: &all,
        },
    ];
    view::render(&Index {
        locale: "en",
        applications: &applications,
        assets: crate::support::views::assets(),
    })
}

#[test]
fn authorized_applications_view_matches_haml() {
    let fixtures = fixtures();
    assert_eq!(view::page_title("en"), fixtures["available"].page_title);
    assert_eq!(body(true), fixtures["available"].body);
    assert_eq!(body(false), fixtures["unavailable"].body);
}
