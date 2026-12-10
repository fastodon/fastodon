use crate::support::views::assets_class_first;
use std::collections::HashMap;

use mastodon::app::views::settings::featured_tags::index;
use mastodon::app::views::settings::profiles::show as profiles_show;
use mastodon::app::views::settings::shared::profile_navigation::{self, ProfileNavigation};
use mastodon::app::views::settings::shared::profile_new_notice;

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Case {
    Page {
        body: String,
        page_title: String,
        heading: String,
    },
    Body(String),
}

impl Case {
    fn body(&self) -> &str {
        match self {
            Case::Page { body, .. } => body,
            Case::Body(body) => body,
        }
    }
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/settings_profile_shared.json"))
        .expect("fixture parses")
}

fn navigation(path: &str) -> String {
    profile_navigation::render(&ProfileNavigation {
        locale: "en",
        current_path: path,
        profile_path: "/settings/profile",
        verification_path: "/settings/verification",
        featured_tags_path: "/settings/featured_tags",
        assets: assets_class_first(),
    })
}

#[test]
fn the_settings_profile_shared_partials_match_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(
        profile_new_notice::render("en", assets_class_first(), "/profile/edit"),
        cases["profile_new_notice"].body()
    );

    assert_eq!(
        navigation("/settings/profile"),
        cases["profile_navigation_profile"].body()
    );
    assert_eq!(
        navigation("/settings/verification"),
        cases["profile_navigation_verification"].body()
    );
    assert_eq!(
        navigation("/settings/featured_tags"),
        cases["profile_navigation_featured_tags"].body()
    );

    let Case::Page {
        body,
        page_title,
        heading,
    } = &cases["index"]
    else {
        panic!("index case is a page");
    };
    assert_eq!(index::page_title("en"), *page_title);
    assert_eq!(
        index::heading("en", &navigation("/settings/featured_tags")),
        *heading
    );
    assert_eq!(
        index::render(&profile_new_notice::render(
            "en",
            assets_class_first(),
            "/profile/edit"
        )),
        *body
    );

    let Case::Page {
        body,
        page_title,
        heading,
    } = &cases["profiles_show"]
    else {
        panic!("profiles_show case is a page");
    };
    assert_eq!(profiles_show::page_title("en"), *page_title);
    assert_eq!(
        profiles_show::heading("en", &navigation("/settings/profile")),
        *heading
    );
    assert_eq!(
        profiles_show::render(&profile_new_notice::render(
            "en",
            assets_class_first(),
            "/profile/edit"
        )),
        *body
    );
}
