use mastodon::app::helpers::application_helper as helper;
use mastodon::config::propshaft::{material_symbol_path, phosphor_icon_path, Assets};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/application_helper.json")).expect("fixture")
}

fn material_symbols(fixture: &Value) -> Assets {
    Assets::from_svgs(
        fixture["material_symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    material_symbol_path(row["icon"].as_str().unwrap()),
                    row["source"].as_str().unwrap().to_owned(),
                )
            }),
    )
}

fn html(cell: &Value) -> &str {
    cell["value"]
        .as_str()
        .unwrap_or_else(|| panic!("unexpected fixture cell {cell}"))
}

#[test]
fn friendly_number_to_human_matches_rails() {
    let fixture = fixture();
    let corpus = fixture["friendly_number_to_human"].as_array().unwrap();
    assert!(corpus.len() > 50, "corpus shrank to {}", corpus.len());

    let mut distinct = std::collections::BTreeSet::new();

    for row in corpus {
        let locale = row["locale"].as_str().unwrap();
        let number = row["number"].as_i64().unwrap();
        let expected = html(&row["result"]);
        distinct.insert(expected.to_owned());

        assert_eq!(
            helper::friendly_number_to_human(number, locale).as_deref(),
            Some(expected),
            "friendly_number_to_human({number}, {locale})"
        );
    }

    assert!(
        distinct.len() > 20,
        "only {} distinct outputs — the corpus is degenerate",
        distinct.len()
    );
}

#[test]
fn label_for_scope_matches_rails() {
    let fixture = fixture();

    let defaults: Vec<&str> = fixture["default_scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scope| scope.as_str().unwrap())
        .collect();
    assert_eq!(
        defaults,
        mastodon::models::session_activation::DEFAULT_SCOPES
            .split(' ')
            .collect::<Vec<_>>()
    );

    let mut danger = 0;
    let mut plain = 0;

    for row in fixture["label_for_scope"].as_array().unwrap() {
        let scope = row["scope"].as_str().unwrap();
        let description = html(&row["description"]);
        let description = if row["description_html_safe"].as_bool().unwrap() {
            mastodon::vendor::action_view::Content::safe(description)
        } else {
            mastodon::vendor::action_view::Content::text(description)
        };
        let expected = html(&row["html"]);

        if expected.contains("scope-danger") {
            danger += 1;
        } else {
            plain += 1;
            assert!(
                expected.contains(r#"<samp class="">"#),
                "a non-default scope must render an EMPTY class: {expected}"
            );
        }

        assert_eq!(
            helper::label_for_scope(scope, &description),
            expected,
            "label_for_scope({scope:?})"
        );
    }

    assert_eq!(danger, 3, "the three default scopes must all be dangerous");
    assert!(plain >= 4, "only {plain} non-default scopes");
    assert!(
        fixture["label_for_scope"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["description_html_safe"] == true),
        "the missing-translation row is what distinguishes safe from escaped"
    );
}

#[test]
fn conditional_link_to_matches_rails() {
    let fixture = fixture();
    let mut links = 0;
    let mut spans = 0;

    for row in fixture["conditional_link_to"].as_array().unwrap() {
        let condition = row["condition"].as_bool().unwrap();
        let current_page = row["current_page"].as_bool().unwrap();
        let name = row["name"].as_str().unwrap();
        let href = row["options"].as_str().unwrap();
        let options: Vec<(&str, &str)> = row["html_options"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str().unwrap()))
            .collect();
        let expected = html(&row["html"]);

        if expected.starts_with("<a") {
            links += 1;
        } else {
            spans += 1;
        }

        assert_eq!(
            helper::conditional_link_to(condition, current_page, name, href, &options),
            expected,
            "conditional_link_to({condition}, current_page: {current_page}, {name:?})"
        );
    }

    assert!(links >= 2 && spans >= 3, "{links} links / {spans} spans");
}

#[test]
fn provider_labels_match_rails() {
    let fixture = fixture();
    let mut fallbacks = 0;

    for row in fixture["provider_labels"].as_array().unwrap() {
        let provider = row["provider"].as_str().unwrap();
        let exists = row["translation_exists"].as_bool().unwrap();
        let translation = html(&row["translation"]);
        let fallback = row["fallback"].as_str().unwrap();

        assert_eq!(
            helper::provider_sign_in_label(None, None, provider),
            fallback,
            "the chomp/capitalize fallback for {provider:?}"
        );

        if !exists {
            fallbacks += 1;
        } else {
            assert_eq!(
                helper::provider_sign_in_label(None, Some(translation), provider),
                translation
            );
        }

        assert_eq!(
            helper::provider_sign_in_label(Some("Custom"), Some(translation), provider),
            "Custom"
        );
        assert_eq!(
            helper::provider_sign_in_label(Some("   "), Some(translation), provider),
            translation
        );
    }

    assert!(
        fallbacks >= 2,
        "only {fallbacks} providers lacked a translation"
    );

    for row in fixture["provider_sign_in_link"].as_array().unwrap() {
        assert_eq!(
            helper::provider_sign_in_link(
                row["label"].as_str().unwrap(),
                row["href"].as_str().unwrap(),
                row["provider"].as_str().unwrap()
            ),
            html(&row["html"])
        );
    }
}

#[test]
fn every_material_symbol_matches_rails() {
    let fixture = fixture();
    let corpus = fixture["material_symbols"].as_array().unwrap();
    assert!(corpus.len() > 300, "only {} icons", corpus.len());
    let assets = material_symbols(&fixture);

    for row in corpus {
        let icon = row["icon"].as_str().unwrap();
        assert_eq!(
            helper::material_symbol(&assets, icon),
            html(&row["html"]),
            "material_symbol({icon:?})"
        );
    }
}

#[test]
fn material_symbol_options_match_rails() {
    let fixture = fixture();
    let assets = material_symbols(&fixture);
    assert!(assets.material_symbol("check").is_some(), "the check icon");

    let mut with_data = 0;
    let mut without_whitespace = 0;

    for row in fixture["material_symbol_options"].as_array().unwrap() {
        let attributes = row["attributes"].as_object().unwrap();
        let class = attributes.get("class").and_then(Value::as_str);
        let whitespace = attributes
            .get("whitespace")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let data: Vec<(String, String)> = attributes
            .get("data")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
                    .collect()
            })
            .unwrap_or_default();

        if !data.is_empty() {
            with_data += 1;
        }
        if !whitespace {
            without_whitespace += 1;
        }

        let expected = html(&row["html"]);
        assert!(
            !expected.contains("role=") && !expected.contains("title="),
            "inline_svg dropped neither role nor title: {expected}"
        );

        assert_eq!(
            helper::material_symbol_with(&assets, "check", class, &data, whitespace),
            expected,
            "material_symbol(check, {:?})",
            row["attributes"]
        );
    }

    assert!(
        with_data >= 2,
        "only {with_data} rows carried data attributes"
    );
    assert!(
        without_whitespace >= 2,
        "only {without_whitespace} rows turned the trailing space off"
    );
}

#[test]
fn a_missing_icon_renders_the_placeholder_rails_renders() {
    let fixture = fixture();
    let corpus = fixture["missing_icons"].as_array().unwrap();
    assert!(corpus.len() >= 4);

    for row in corpus {
        let icon = row["icon"].as_str().unwrap();
        assert_eq!(
            helper::material_symbol(&Assets::default(), icon),
            html(&row["html"]),
            "material_symbol({icon:?}) with no file"
        );
    }
}

fn phosphor_icons(fixture: &Value) -> Assets {
    Assets::from_svgs(
        fixture["phosphor_icons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    phosphor_icon_path(row["icon"].as_str().unwrap()),
                    row["source"].as_str().unwrap().to_owned(),
                )
            }),
    )
}

#[test]
fn every_phosphor_icon_matches_rails() {
    let fixture = fixture();
    let corpus = fixture["phosphor_icons"].as_array().unwrap();
    assert!(!corpus.is_empty());
    let assets = phosphor_icons(&fixture);

    for row in corpus {
        let icon = row["icon"].as_str().unwrap();
        assert_eq!(
            helper::phosphor_icon(&assets, icon),
            html(&row["html"]),
            "phosphor_icon({icon:?})"
        );
    }

    let first = corpus[0]["icon"].as_str().unwrap();
    for row in fixture["phosphor_icon_options"].as_array().unwrap() {
        let attributes = row["attributes"].as_object().unwrap();
        let class = attributes.get("class").and_then(Value::as_str);
        let whitespace = attributes
            .get("whitespace")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        assert_eq!(
            helper::phosphor_icon_with(&assets, first, class, whitespace),
            html(&row["html"]),
            "phosphor_icon({first:?}, {attributes:?})"
        );
    }

    assert_eq!(
        helper::phosphor_icon(&Assets::default(), "no_such_icon_here"),
        html(&fixture["missing_phosphor_icon"])
    );
}

#[test]
fn the_untransformed_icons_match_rails() {
    let fixture = fixture();
    let corpus = fixture["plain_icons"].as_array().unwrap();
    assert_eq!(corpus.len(), 2);

    for row in corpus {
        let name = row["name"].as_str().unwrap();
        let assets =
            Assets::from_svgs([(name.to_owned(), row["source"].as_str().unwrap().to_owned())]);
        assert_eq!(
            helper::inline_svg_tag(&assets, name),
            html(&row["html"]),
            "inline_svg_tag({name:?})"
        );
    }
}

#[test]
fn the_logo_symbols_match_rails() {
    use mastodon::app::helpers::branding_helper;

    let fixture = fixture();
    let corpus = fixture["logo_symbols"].as_array().unwrap();
    assert_eq!(corpus.len(), 2);
    let assets = Assets::from_svgs(corpus.iter().map(|row| {
        (
            row["name"].as_str().unwrap().to_owned(),
            row["source"].as_str().unwrap().to_owned(),
        )
    }));

    assert_eq!(
        branding_helper::logo_as_symbol_icon(&assets),
        html(&corpus[0]["html"]),
        "logo_as_symbol_icon"
    );
    assert_eq!(
        branding_helper::logo_as_symbol_wordmark(&assets),
        html(&corpus[1]["html"]),
        "logo_as_symbol_wordmark"
    );
}

#[test]
fn interrelationships_icon_matches_rails() {
    let fixture = fixture();
    let assets = material_symbols(&fixture);

    let mut rendered = 0;
    let mut empty = 0;

    for row in fixture["interrelationships"].as_array().unwrap() {
        let following = row["following"].as_bool().unwrap();
        let followed_by = row["followed_by"].as_bool().unwrap();
        let locale = row["locale"].as_str().unwrap();
        let expected = html(&row["html"]);

        match helper::interrelationships_icon(&assets, following, followed_by, locale) {
            Some(html) => {
                rendered += 1;
                assert_eq!(
                    html, expected,
                    "interrelationships_icon({following}, {followed_by}, {locale})"
                );
            }
            None => {
                empty += 1;
                assert_eq!(expected, "", "no relationship must render nothing");
            }
        }
    }

    assert_eq!(rendered, 6);
    assert_eq!(empty, 2);
}

#[test]
fn recent_tag_usage_formats_like_rails() {
    let fixture = fixture();
    let block = &fixture["recent_tag_usage"];

    for row in block["counts"].as_array().unwrap() {
        let people = row["people"].as_i64().unwrap();
        assert_eq!(
            helper::recent_tag_usage_count(people, "en").as_deref(),
            Some(row["formatted"].as_str().unwrap()),
            "number_with_delimiter({people})"
        );
    }

    let today: chrono::NaiveDate = block["today"].as_str().unwrap().parse().expect("a date");
    let start: chrono::NaiveDate = block["window_start"]
        .as_str()
        .unwrap()
        .parse()
        .expect("a date");
    assert_eq!(helper::recent_tag_usage_window(today), (start, today));
}

#[test]
fn cdn_host_matches_rails() {
    let fixture = fixture();
    let block = &fixture["cdn_host"];
    let env = mastodon::config::env::Env::from_iter(std::iter::empty());

    assert_eq!(helper::cdn_host(&env), block["value"].as_str());
    assert_eq!(
        helper::cdn_host_present(&env),
        block["present"].as_bool().unwrap()
    );

    let blank = mastodon::config::env::Env::from_iter([("CDN_HOST".to_owned(), String::new())]);
    assert!(!helper::cdn_host_present(&blank));
    let set = mastodon::config::env::Env::from_iter([(
        "CDN_HOST".to_owned(),
        "https://cdn.example".to_owned(),
    )]);
    assert!(helper::cdn_host_present(&set));
}

#[test]
fn html_attributes_and_the_theme_color_match_rails() {
    use mastodon::app::helpers::theme_helper;
    use mastodon::app::lib::themes::Themes;

    let fixture = fixture();
    let themes = Themes::load_default().expect("config/themes.yml");
    let corpus = fixture["html_attributes"].as_array().unwrap();
    assert_eq!(corpus.len(), 5);

    for row in corpus {
        let setting = |key: &str| row["user_settings"].get(key).and_then(Value::as_str);
        let color_scheme = theme_helper::page_color_scheme(None, setting("web.color_scheme"));
        let attributes = helper::html_attributes(
            "en",
            row["html_classes"].as_str().unwrap(),
            theme_helper::contrast(setting("web.contrast")),
            color_scheme,
            theme_helper::theme_color(
                themes.available_theme_colors(row["theme"].as_str().unwrap()),
                setting("web.theme_color"),
                row["site_theme_color"].as_str(),
            ),
        );
        let expected: Vec<(String, String)> = row["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().unwrap().to_owned(),
                    pair[1].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let actual: Vec<(String, String)> = attributes
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        assert_eq!(actual, expected, "{row}");
    }
}
