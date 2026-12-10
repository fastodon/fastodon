use mastodon::app::lib::tag_manager::TagManager;
use mastodon::app::services::fetch_link_card::{parse_urls, SelectedUrl};
use serde_json::Value;
use std::collections::HashSet;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/fetch_link_card.jsonl"
);
const CONFIG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/fetch_link_card_config.json"
);

fn expected(outcome: &Value) -> SelectedUrl {
    match outcome["kind"].as_str().unwrap() {
        "some" => SelectedUrl::Some(outcome["url"].as_str().unwrap().to_owned()),
        "none" => SelectedUrl::None,
        "raised" => SelectedUrl::Raised,
        other => panic!("unknown outcome kind {other:?}"),
    }
}

#[test]
fn parse_urls_matches_ruby() {
    let config: Value = serde_json::from_str(&std::fs::read_to_string(CONFIG).unwrap()).unwrap();
    let web_domain = config["web_domain"].as_str().unwrap();
    let tag_manager = TagManager::new(web_domain, web_domain);

    let body = std::fs::read_to_string(FIXTURE).unwrap();
    let mut count = 0;
    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        let row: Value = serde_json::from_str(line).unwrap();
        let label = row["label"].as_str().unwrap();
        let local = row["local"].as_bool().unwrap();
        let text = row["text"].as_str().unwrap();
        let mention_hrefs: HashSet<String> = row["mention_hrefs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();

        let got = parse_urls(local, text, &mention_hrefs, &tag_manager);
        let want = expected(&row["outcome"]);
        assert_eq!(got, want, "row {label:?}: text={text:?}");
        count += 1;
    }
    assert!(count >= 30, "corpus shrank unexpectedly: {count} rows");
}

#[test]
fn the_oembed_mapping_matches_rails() {
    use mastodon::app::services::fetch_link_card_service::{attempt_oembed, OembedOutcome};
    use mastodon::models::preview_card::Type as CardType;

    let corpus: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/fetch_link_card_oembed.json"))
            .expect("fixture");
    let corpus = corpus.as_array().expect("an array");
    assert!(corpus.len() >= 14, "corpus shrank to {}", corpus.len());

    let mut declined = 0;
    let mut crashes = 0;
    let mut kinds = std::collections::BTreeSet::new();

    for row in corpus {
        let name = row["name"].as_str().unwrap();
        let embed = &row["embed"];
        let endpoint = row["endpoint"].as_str().unwrap();
        let actual = attempt_oembed(embed, endpoint);

        if row["result"].get("raise").is_some() {
            crashes += 1;
            assert_eq!(
                actual,
                OembedOutcome::Declined,
                "{name}: CLAUDE.md D64 — an unrepresentable type must decline, not crash"
            );
            continue;
        }

        let returned = row["result"]["value"].as_bool().expect("a bool");
        let card = &row["card"];

        if !returned {
            declined += 1;
            assert_eq!(actual, OembedOutcome::Declined, "{name}");
            continue;
        }

        let OembedOutcome::Card(actual) = actual else {
            panic!("{name}: expected a card, got Declined");
        };

        let expected_type = CardType::from_name(card["type"].as_str().unwrap()).expect("a type");
        kinds.insert(expected_type.name());

        assert_eq!(actual.card_type, expected_type, "{name}: type");
        assert_eq!(
            actual.title,
            card["title"].as_str().unwrap(),
            "{name}: title"
        );
        assert_eq!(
            actual.author_name,
            card["author_name"].as_str().unwrap(),
            "{name}: author_name"
        );
        assert_eq!(
            actual.author_url,
            card["author_url"].as_str().unwrap(),
            "{name}: author_url"
        );
        assert_eq!(
            actual.provider_name,
            card["provider_name"].as_str().unwrap(),
            "{name}: provider_name"
        );
        assert_eq!(
            actual.provider_url,
            card["provider_url"].as_str().unwrap(),
            "{name}: provider_url"
        );
        assert_eq!(
            i64::from(actual.width),
            card["width"].as_i64().unwrap(),
            "{name}: width"
        );
        assert_eq!(
            i64::from(actual.height),
            card["height"].as_i64().unwrap(),
            "{name}: height"
        );
        assert_eq!(actual.html, card["html"].as_str().unwrap(), "{name}: html");
        assert_eq!(
            actual.embed_url,
            card["embed_url"].as_str().unwrap(),
            "{name}: embed_url"
        );
        assert_eq!(
            actual.image_remote_url.as_deref(),
            card["image_remote_url"].as_str(),
            "{name}: image_remote_url"
        );
    }

    assert_eq!(crashes, 2, "the two CLAUDE.md D64 rows vanished");
    assert!(declined >= 3, "only {declined} declining rows");
    assert_eq!(
        kinds.len(),
        3,
        "link, photo and video must all be exercised (rich always declines)"
    );
}

#[test]
fn the_call_and_opengraph_guards_follow_the_source() {
    use mastodon::app::services::fetch_link_card_service as service;

    assert!(!service::opengraph_worth_saving("", ""));
    assert!(!service::opengraph_worth_saving("   ", "\n"));
    assert!(service::opengraph_worth_saving("T", ""));
    assert!(service::opengraph_worth_saving("", "<iframe></iframe>"));

    let both = service::attribution(true, true, Some(true), true);
    assert!(both.author_account);
    assert!(!both.unverified_author_account);

    let trendable_only = service::attribution(true, false, Some(true), true);
    assert!(trendable_only.author_account);
    assert!(
        trendable_only.unverified_author_account,
        "a local account that cannot be attributed is ALSO recorded as unverified"
    );

    let remote = service::attribution(true, false, Some(false), false);
    assert!(!remote.author_account);
    assert!(!remote.unverified_author_account);

    let none = service::attribution(false, true, Some(true), true);
    assert_eq!(none, service::Attribution::default());

    assert_eq!(
        service::fetch_lock_name("https://a.example/x"),
        "fetch:https://a.example/x"
    );
    assert_eq!(service::attach_card_lock_name(42), "attach_card:42");

    assert_eq!(service::accept_language("en"), "en, *;q=0.5");
    assert_eq!(service::user_agent("Mastodon/4.6.3"), "Mastodon/4.6.3 Bot");

    assert!(service::html_response_usable(200, Some("text/html")));
    assert!(!service::html_response_usable(201, Some("text/html")));
    assert!(!service::html_response_usable(
        200,
        Some("application/xhtml+xml")
    ));
    assert!(!service::html_response_usable(200, None));

    assert_eq!(service::redirected_url("https://a/x", "https://a/x"), None);
    assert_eq!(
        service::redirected_url("https://short/1", "https://a/x"),
        Some("https://a/x".to_owned())
    );
}
