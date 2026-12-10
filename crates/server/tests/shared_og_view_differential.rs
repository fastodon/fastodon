use std::collections::HashMap;

use mastodon::app::views::shared::og::{self, Og};

fn oracle() -> HashMap<String, String> {
    let raw: HashMap<String, serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/shared_og.json")).expect("fixture parses");
    raw.into_iter()
        .filter_map(|(key, value)| value.as_str().map(|value| (key, value.to_owned())))
        .collect()
}

fn base<'a>() -> Og<'a> {
    Og {
        locale: "en",
        description: "",
        site_hostname: "local.example",
        url: "https://local.example/about",
        title: "local.example",
        image_url: "https://local.example/packs/images/preview.png",
        image_width: og::DEFAULT_WIDTH,
        image_height: og::DEFAULT_HEIGHT,
    }
}

#[test]
fn the_opengraph_partial_matches_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(
        og::render(&Og {
            description: "A friendly server",
            image_url: "https://local.example/system/thumbnail@1x.png",
            image_width: "1600",
            image_height: "900",
            ..base()
        }),
        cases["with_thumbnail"]
    );

    let fallback = og::default_description("en");
    assert_eq!(
        og::render(&Og {
            description: &fallback,
            ..base()
        }),
        cases["without_thumbnail"]
    );

    assert_eq!(
        og::render(&Og {
            description: "Join <us> now",
            ..base()
        }),
        cases["explicit_description"]
    );
}

#[derive(serde::Deserialize)]
struct Interstitial {
    body: String,
    header_tags: String,
    body_classes: String,
}

#[test]
fn the_terms_of_service_interstitial_matches_the_haml_oracle() {
    use mastodon::app::views::terms_of_service_interstitial::show::{self, Show};

    let raw: HashMap<String, serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/shared_og.json")).expect("fixture parses");
    let page = |key: &str| -> Interstitial {
        serde_json::from_value(raw[key].clone()).expect("page parses")
    };

    let base = Show {
        locale: "en",
        domain: "local.example",
        effective_date: None,
        terms_of_service_path: "/terms-of-service",
    };

    let past = page("interstitial_past");
    assert_eq!(show::render(&base), past.body);
    assert_eq!(show::header_tags(), past.header_tags);
    assert_eq!(show::BODY_CLASSES, past.body_classes);

    let future = page("interstitial_future");
    assert_eq!(
        show::render(&Show {
            effective_date: Some(show::EffectiveDate {
                iso: "2100-03-04",
                localized: "Mar 04, 2100",
            }),
            ..base
        }),
        future.body
    );
}
