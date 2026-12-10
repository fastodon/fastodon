use crate::support::corpus::boolean;
use crate::support::corpus::unhex_text;
use mastodon::app::helpers::statuses_helper::{
    self, media_category, media_counts, poll_summary, preview_card_aspect_ratio_classname,
    status_classnames, status_description, visibility_icon, MediaCategory, SeoObject,
};
use mastodon::app::serializers::seo::person_serializer::Person;
use mastodon::app::serializers::seo::profile_page_serializer::ProfilePage;
use mastodon::app::serializers::seo::social_media_posting_serializer::{
    Media, MediaKind, QuotedStatus, SocialMediaPosting,
};
use mastodon::models::status::Visibility;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn visibility_icon_matches_ruby() {
    let corpus = rows("statuses_helper_visibility_icon.tsv");
    assert_eq!(corpus.len(), 5, "a visibility was added or removed");

    for row in &corpus {
        let visibility = Visibility::from_name(&row[0]).expect("known visibility");
        let expected = if row[1] == "<nil>" {
            None
        } else {
            Some(row[1].as_str())
        };
        assert_eq!(visibility_icon(visibility), expected, "icon for {}", row[0]);
    }
}

#[test]
fn status_classnames_matches_ruby() {
    for row in rows("statuses_helper_classnames.tsv") {
        let is_quote = boolean(&row[0]);
        let quote_present = row[1] == "present";
        let expected = if row[2] == "<nil>" {
            None
        } else {
            Some(row[2].as_str())
        };
        assert_eq!(
            status_classnames(is_quote, quote_present),
            expected,
            "classnames is_quote={is_quote} quote={}",
            row[1]
        );
    }
}

#[test]
fn preview_card_aspect_ratio_matches_ruby() {
    for row in rows("statuses_helper_aspect_ratio.tsv") {
        let card_type = &row[0];
        let image_present = boolean(&row[1]);
        let width: i64 = row[2].parse().expect("width");
        let height: i64 = row[3].parse().expect("height");
        assert_eq!(
            preview_card_aspect_ratio_classname(card_type, image_present, width, height),
            row[4],
            "aspect type={card_type} image={image_present} {width}x{height}",
        );
    }
}

#[test]
fn media_counts_matches_ruby() {
    for row in rows("statuses_helper_media_counts.tsv") {
        let types: Vec<&str> = if row[0] == "<none>" {
            Vec::new()
        } else {
            row[0].split(',').collect()
        };

        let expected: Option<Vec<(MediaCategory, u32)>> = if row[1] == "<nil>" {
            None
        } else {
            Some(
                row[1]
                    .split('|')
                    .map(|pair| {
                        let (key, value) = pair.split_once(':').expect("cat:count");
                        let category = match key {
                            "image" => MediaCategory::Image,
                            "video" => MediaCategory::Video,
                            "audio" => MediaCategory::Audio,
                            other => panic!("unknown category {other:?}"),
                        };
                        (category, value.parse::<u32>().expect("count"))
                    })
                    .collect(),
            )
        };

        assert_eq!(
            media_counts(&types),
            expected,
            "media_counts for {}",
            row[0]
        );
    }
}

#[test]
fn media_category_classifies_gifv_and_unknown_as_image() {
    assert_eq!(media_category("image"), MediaCategory::Image);
    assert_eq!(media_category("gifv"), MediaCategory::Image);
    assert_eq!(media_category("unknown"), MediaCategory::Image);
    assert_eq!(media_category("video"), MediaCategory::Video);
    assert_eq!(media_category("audio"), MediaCategory::Audio);
}

#[test]
fn runtime_i18n_matches_every_configured_locale() {
    for row in rows("statuses_helper_i18n.tsv") {
        let locale = &row[0];
        assert_eq!(
            statuses_helper::media_summary(locale, &["image", "image", "video", "audio"],)
                .as_deref(),
            Some(unhex_text(&row[1]).as_str()),
            "media {locale}"
        );
        assert_eq!(
            statuses_helper::status_text_summary(locale, "warning").as_deref(),
            Some(unhex_text(&row[2]).as_str()),
            "warning {locale}"
        );
        assert_eq!(
            statuses_helper::localized_nothing_here(locale, None),
            unhex_text(&row[3]),
            "nothing_here {locale}"
        );
    }
}

#[test]
fn poll_summary_matches_ruby() {
    let cases: &[(&str, Option<Vec<&str>>)] = &[
        ("no_poll", None),
        ("empty", Some(vec![])),
        ("single", Some(vec!["Yes"])),
        ("two", Some(vec!["Yes", "No"])),
        ("with_spaces", Some(vec!["a b", " c "])),
    ];

    for row in rows("statuses_helper_poll_summary.tsv") {
        let (_, options) = cases
            .iter()
            .find(|(label, _)| *label == row[0])
            .unwrap_or_else(|| panic!("unlabelled poll case {}", row[0]));

        let owned: Option<Vec<String>> = options
            .as_ref()
            .map(|v| v.iter().map(|s| s.to_string()).collect());
        let expected = if row[2] == "<nil>" {
            None
        } else {
            Some(unhex_text(&row[2]))
        };

        assert_eq!(
            poll_summary(owned.as_deref()),
            expected,
            "poll_summary {}",
            row[0]
        );
    }
}

#[test]
fn text_summary_gate_matches_ruby() {
    for row in rows("statuses_helper_text_summary.tsv") {
        let spoiler = unhex_text(&row[1]);
        assert_eq!(
            statuses_helper::has_text_summary(&spoiler),
            boolean(&row[2]),
            "text_summary gate {}",
            row[0]
        );
    }
}

#[test]
fn status_description_matches_ruby() {
    fn opt(cell: &str) -> Option<String> {
        if cell == "<nil>" {
            None
        } else {
            Some(unhex_text(cell))
        }
    }

    for row in rows("statuses_helper_description.tsv") {
        let media = opt(&row[0]);
        let text_summary = opt(&row[1]);
        let spoiler_blank = boolean(&row[2]);
        let text = unhex_text(&row[3]);
        let poll = opt(&row[4]);
        let expected = unhex_text(&row[5]);

        assert_eq!(
            status_description(
                media.as_deref(),
                text_summary.as_deref(),
                spoiler_blank,
                &text,
                poll.as_deref(),
            ),
            expected,
            "status_description row {media:?}/{text_summary:?}/{spoiler_blank}/{text:?}/{poll:?}",
        );
    }
}

#[test]
fn nothing_here_matches_ruby() {
    let body = std::fs::read_to_string(format!("{FIXTURES}statuses_helper_nothing_here_body.txt"))
        .expect("the rendered I18n body — regenerate the fixtures");

    for row in rows("statuses_helper_nothing_here.tsv") {
        let extra = if row[0] == "<default>" {
            None
        } else {
            Some(unhex_text(&row[0]))
        };
        assert_eq!(
            statuses_helper::nothing_here(extra.as_deref(), &body),
            unhex_text(&row[1]),
            "nothing_here({extra:?})"
        );
    }
}

#[test]
fn prefers_autoplay_matches_ruby() {
    let corpus = rows("statuses_helper_autoplay.tsv");
    assert!(corpus.len() >= 45, "corpus shrank: {}", corpus.len());

    let mut fell_through = 0;
    for row in &corpus {
        let param = unhex_text(&row[0]);
        let param = (param != "<nil>").then_some(param);
        let setting = match row[1].as_str() {
            "<nil>" => None,
            other => Some(boolean(other)),
        };
        let expected = boolean(&row[2]);
        assert_eq!(
            statuses_helper::prefers_autoplay(param.as_deref(), setting),
            expected,
            "prefers_autoplay({param:?}, {setting:?})"
        );
        if param.as_deref() == Some("0") && setting == Some(true) && expected {
            fell_through += 1;
        }
    }
    assert_eq!(
        fell_through, 1,
        "the `?autoplay=0` fall-through row is gone"
    );
}

fn person(facts: &Value) -> Person {
    let text = |key: &str| facts[key].as_str().expect(key).to_owned();
    let count = |key: &str| facts[key].as_i64().expect(key);
    Person {
        display_name: text("display_name"),
        username: text("username"),
        local_username_and_domain: text("local_username_and_domain"),
        url: facts["url"].as_str().map(str::to_owned),
        followers_count: count("followers_count"),
        following_count: count("following_count"),
        statuses_count: count("statuses_count"),
        note: text("note"),
        image: text("image"),
    }
}

fn posting(facts: &Value) -> SocialMediaPosting {
    let text = |key: &str| facts[key].as_str().expect(key).to_owned();
    let count = |key: &str| facts[key].as_i64().expect(key);
    SocialMediaPosting {
        url: text("url"),
        date_published: text("date_published"),
        date_modified: facts["date_modified"].as_str().map(str::to_owned),
        text: text("text"),
        favourites_count: count("favourites_count"),
        reblogs_count: count("reblogs_count"),
        replies_count: count("replies_count"),
        media: facts["media"]
            .as_array()
            .expect("media")
            .iter()
            .map(|media| {
                let text = |key: &str| media[key].as_str().expect(key).to_owned();
                Media {
                    kind: MediaKind::from_type(media["type"].as_str()),
                    upload_date: text("upload_date"),
                    content_url: text("content_url"),
                    thumbnail_url: text("thumbnail_url"),
                    embed_url: text("embed_url"),
                    description: media["description"].as_str().map(str::to_owned),
                    meta: media["meta"].clone(),
                }
            })
            .collect(),
        quote: match &facts["quote"] {
            Value::Null => None,
            Value::String(missing) if missing == "missing" => Some(QuotedStatus::Missing),
            quote => Some(QuotedStatus::Present {
                url: quote["url"].as_str().map(str::to_owned),
            }),
        },
        preview_card_url: facts["preview_card_url"].as_str().map(str::to_owned),
        reply: facts["reply"].as_bool().expect("reply"),
        thread_url: facts["thread_url"].as_str().map(str::to_owned),
        author: person(&facts["author"]),
    }
}

#[test]
fn render_seo_schema_matches_ruby() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/statuses_helper_seo.json"))
        .expect("valid JSON");
    assert_eq!(cases.len(), 12, "an SEO case was added or removed");
    for case in &cases {
        let label = case["label"].as_str().expect("label");
        let facts = &case["facts"];
        let rendered = if facts.get("main_entity").is_some() {
            let page = ProfilePage {
                date_published: facts["date_published"]
                    .as_str()
                    .expect("published")
                    .to_owned(),
                date_modified: facts["date_modified"]
                    .as_str()
                    .expect("modified")
                    .to_owned(),
                main_entity: person(&facts["main_entity"]),
            };
            statuses_helper::render_seo_schema(SeoObject::Account(&page))
        } else {
            statuses_helper::render_seo_schema(SeoObject::Status(&posting(facts)))
        };
        match case.get("error") {
            // `NoMethodError`: `file.meta.dig` on an image without meta.
            Some(error) => assert!(rendered.is_err(), "{label} raises {error} upstream"),
            None => assert_eq!(
                rendered.expect(label),
                case["html"].as_str().expect("html"),
                "{label}"
            ),
        }
    }
}
