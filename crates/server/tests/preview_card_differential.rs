use crate::support::corpus::{boolean, unescape_lenient};
use mastodon::models::preview_card::{self, LinkType, Provider, TrendFacts, Type};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape_lenient)
        .into_iter()
        .skip(1)
        .collect()
}

fn tri(cell: &str) -> Option<bool> {
    match cell {
        "nil" => None,
        other => Some(boolean(other)),
    }
}

#[test]
fn the_constants_match_ruby() {
    let get = |key: &str| -> String {
        rows("preview_card_constants.tsv")
            .into_iter()
            .find(|row| row[0] == key)
            .unwrap_or_else(|| panic!("no {key}"))[1]
            .clone()
    };

    assert_eq!(
        get("image_mime_types"),
        preview_card::IMAGE_MIME_TYPES.join(",")
    );
    assert_eq!(get("limit"), preview_card::LIMIT.to_string());
    assert_eq!(
        get("url_character_limit"),
        preview_card::URL_CHARACTER_LIMIT.to_string()
    );
    assert_eq!(get("type_link"), Type::Link.as_i32().to_string());
    assert_eq!(get("type_rich"), Type::Rich.as_i32().to_string());
    assert_eq!(
        get("link_type_article"),
        LinkType::Article.as_i32().to_string()
    );
}

fn parse_type(name: &str) -> Type {
    match name {
        "link" => Type::Link,
        "photo" => Type::Photo,
        "video" => Type::Video,
        "rich" => Type::Rich,
        other => panic!("bad type {other:?}"),
    }
}

fn parse_link_type(name: &str) -> LinkType {
    match name {
        "unknown" => LinkType::Unknown,
        "article" => LinkType::Article,
        other => panic!("bad link_type {other:?}"),
    }
}

#[test]
fn appropriate_for_trends_matches_ruby() {
    for row in rows("preview_card_trends.tsv") {
        let title = match row[2].as_str() {
            "<blank>" => "",
            other => other,
        };
        let provider_name = match row[4].as_str() {
            "<blank>" => "",
            other => other,
        };
        let facts = TrendFacts {
            card_type: parse_type(&row[0]),
            link_type: parse_link_type(&row[1]),
            title,
            description: "D",
            has_image: boolean(&row[3]),
            provider_name,
        };
        assert_eq!(
            preview_card::appropriate_for_trends(&facts),
            boolean(&row[5]),
            "appropriate_for_trends {row:?}"
        );
    }
}

fn parse_provider(cell: &str) -> Option<Provider> {
    if cell == "none" {
        return None;
    }
    let mut trendable = None;
    let mut reviewed = false;
    let mut requested = false;
    for part in cell.split(',') {
        let (key, value) = part.split_once('=').expect("k=v");
        match key {
            "t" => trendable = tri(value),
            "rev" => reviewed = boolean(value),
            "req" => requested = boolean(value),
            other => panic!("bad provider key {other:?}"),
        }
    }
    Some(Provider {
        trendable,
        reviewed_at: reviewed.then_some(1),
        requested_review_at: requested.then_some(1),
    })
}

#[test]
fn trendable_and_review_match_ruby() {
    for row in rows("preview_card_review.tsv") {
        let card_trendable = tri(&row[0]);
        let provider = parse_provider(&row[1]);
        let provider_ref = provider.as_ref();

        assert_eq!(
            preview_card::trendable(card_trendable, provider_ref),
            tri(&row[2]),
            "trendable {row:?}"
        );
        assert_eq!(
            preview_card::requires_review(card_trendable, provider_ref),
            boolean(&row[3]),
            "requires_review {row:?}"
        );
        assert_eq!(
            preview_card::requires_review_notification(card_trendable, provider_ref),
            boolean(&row[4]),
            "requires_review_notification {row:?}"
        );
    }
}

#[test]
fn missing_image_matches_ruby() {
    for row in rows("preview_card_missing_image.tsv") {
        let width = (row[0] != "nil").then(|| row[0].parse::<i64>().unwrap());
        let height = (row[1] != "nil").then(|| row[1].parse::<i64>().unwrap());
        let image_file_name = match row[2].as_str() {
            "nil" => None,
            "<blank>" => Some(""),
            other => Some(other),
        };
        assert_eq!(
            preview_card::missing_image(width, height, image_file_name),
            boolean(&row[3]),
            "missing_image {row:?}"
        );
    }
}

#[test]
fn domain_matches_ruby_and_stays_total_on_the_raising_inputs() {
    for row in rows("preview_card_domain.tsv") {
        let url = &row[0];
        let expected = &row[1];
        let actual = preview_card::domain(url);
        if let Some(class) = expected.strip_prefix("!ERROR:") {
            assert_eq!(actual, None, "domain({url:?}) — Ruby raised {class}");
        } else if expected == "<nil>" {
            assert_eq!(actual, None, "domain({url:?})");
        } else {
            assert_eq!(
                actual.as_deref(),
                Some(expected.as_str()),
                "domain({url:?})"
            );
        }
    }
}
