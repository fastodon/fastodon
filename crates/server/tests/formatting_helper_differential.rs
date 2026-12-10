use mastodon::app::helpers::formatting_helper::{
    self, Field, Poll, StatusContent, SYNDICATED_EMOJI_STYLES,
};
use mastodon::app::lib::text_formatter::{Account, Context, Options};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/formatting_helper.json")).expect("valid JSON")
}

struct FixtureContext {
    tag_urls: Vec<(String, String)>,
    accounts: Vec<(String, Option<String>, Account)>,
}

impl FixtureContext {
    fn new(fixture: &Value) -> Self {
        let tag_urls = fixture["tag_urls"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, url)| (name.clone(), url.as_str().unwrap().to_owned()))
            .collect();
        let accounts = fixture["mention_accounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["key_username"].as_str().unwrap().to_owned(),
                    row["key_domain"].as_str().map(str::to_owned),
                    Account {
                        username: row["username"].as_str().unwrap().to_owned(),
                        domain: row["domain"].as_str().map(str::to_owned),
                        pretty_acct: row["pretty_acct"].as_str().unwrap().to_owned(),
                        url: row["url"].as_str().unwrap().to_owned(),
                    },
                )
            })
            .collect();
        Self { tag_urls, accounts }
    }
}

impl Context for FixtureContext {
    fn tag_url(&self, hashtag: &str) -> String {
        self.tag_urls
            .iter()
            .find(|(name, _)| name == hashtag)
            .map(|(_, url)| url.clone())
            .unwrap_or_else(|| panic!("the generator recorded no tag_url for {hashtag:?}"))
    }

    fn is_local_domain(&self, domain: Option<&str>) -> bool {
        domain.is_none()
    }

    fn find_mention(&self, username: &str, domain: Option<&str>) -> Option<Account> {
        let username = username.to_lowercase();
        let domain = domain.map(str::to_lowercase);
        self.accounts
            .iter()
            .find(|(key_username, key_domain, _)| {
                *key_username == username && *key_domain == domain
            })
            .map(|(_, _, account)| account.clone())
    }
}

#[test]
fn the_syndicated_styles_match_ruby() {
    let fixture = fixture();
    assert_eq!(
        SYNDICATED_EMOJI_STYLES,
        fixture["syndicated_emoji_styles"].as_str().unwrap()
    );
}

#[test]
fn account_field_value_format_matches_ruby() {
    let fixture = fixture();
    let context = FixtureContext::new(&fixture);

    let mut divergences = Vec::new();
    for row in fixture["account_field_value_format"].as_array().unwrap() {
        let value = row["value"].as_str().unwrap();
        let field = Field {
            value: value.to_owned(),
            verified: row["verified"].as_bool().unwrap(),
            account_local: row["account_local"].as_bool().unwrap(),
            value_for_verification: value.to_owned(),
        };
        let with_rel_me = row["with_rel_me"].as_bool().unwrap();
        let actual = formatting_helper::account_field_value_format(&field, with_rel_me, &context);
        let expected = row["html"].as_str().unwrap();
        if actual.as_str() != expected {
            divergences.push(format!(
                "{value:?} verified={} local={} rel_me={with_rel_me}:\n  ruby {expected:?}\n  port {:?}",
                field.verified, field.account_local, actual.as_str()
            ));
        }
    }
    assert!(divergences.is_empty(), "{}", divergences.join("\n"));
}

#[test]
fn account_bio_format_matches_ruby() {
    let fixture = fixture();
    let context = FixtureContext::new(&fixture);

    let mut divergences = Vec::new();
    for row in fixture["account_bio_format"].as_array().unwrap() {
        let note = row["note"].as_str().unwrap();
        let local = row["local"].as_bool().unwrap();
        let actual = formatting_helper::account_bio_format(note, local, &context);
        let expected = row["html"].as_str().unwrap();
        if actual.as_str() != expected {
            divergences.push(format!(
                "{note:?} local={local}:\n  ruby {expected:?}\n  port {:?}",
                actual.as_str()
            ));
        }
    }
    assert!(divergences.is_empty(), "{}", divergences.join("\n"));
}

fn status_from(row: &Value) -> StatusContent {
    StatusContent {
        text: row["text"].as_str().unwrap().to_owned(),
        local: row["local"].as_bool().unwrap(),
        quoted_status_url: None,
        preloaded_accounts: Vec::new(),
        spoiler_text: row["spoiler_text"].as_str().unwrap().to_owned(),
        poll: row["poll_options"].as_array().map(|options| Poll {
            multiple: row["poll_multiple"].as_bool().unwrap(),
            options: options
                .iter()
                .map(|o| o.as_str().unwrap().to_owned())
                .collect(),
        }),
    }
}

#[test]
fn status_content_format_matches_ruby() {
    let fixture = fixture();
    let context = FixtureContext::new(&fixture);

    let mut divergences = Vec::new();
    for row in fixture["status_content"].as_array().unwrap() {
        let status = status_from(row);
        let actual = formatting_helper::status_content_format(&status, &context);
        let expected = row["content"].as_str().unwrap();
        if actual.as_str() != expected {
            divergences.push(format!(
                "{:?} local={}:\n  ruby {expected:?}\n  port {:?}",
                status.text,
                status.local,
                actual.as_str()
            ));
        }
    }
    assert!(divergences.is_empty(), "{}", divergences.join("\n"));
}

#[test]
fn rss_status_content_format_matches_ruby() {
    let fixture = fixture();
    let context = FixtureContext::new(&fixture);
    let content_warning = fixture["rss_content_warning"].as_str().unwrap();

    let mut divergences = Vec::new();
    for row in fixture["status_content"].as_array().unwrap() {
        let status = status_from(row);
        let actual =
            formatting_helper::rss_status_content_format(&status, &[], content_warning, &context);
        let expected = row["rss"].as_str().unwrap();
        if actual != expected {
            divergences.push(format!(
                "{:?} local={} spoiler={:?} poll={}:\n  ruby {expected:?}\n  port {actual:?}",
                status.text, status.local, status.spoiler_text, row["poll_index"]
            ));
        }
        assert_eq!(
            row["wrapped"].as_str().unwrap(),
            expected,
            "the corpus should have no custom emojis, so wrapped == rss"
        );
    }
    assert!(divergences.is_empty(), "{}", divergences.join("\n"));
}

#[test]
fn linkify_is_the_local_path_whatever_the_text_is() {
    let fixture = fixture();
    let context = FixtureContext::new(&fixture);

    for row in fixture["status_content"].as_array().unwrap() {
        let text = row["text"].as_str().unwrap();
        if !row["local"].as_bool().unwrap() {
            continue;
        }
        let mut options = Options::new();
        options.preloaded_accounts = Some(Vec::new());
        assert_eq!(
            formatting_helper::linkify(text, options.clone(), &context),
            formatting_helper::html_aware_format(text, true, options, &context),
            "linkify({text:?})"
        );
    }
}

#[test]
fn extract_status_plain_text_is_the_plain_text_formatter() {
    assert_eq!(
        formatting_helper::extract_status_plain_text("<p>a &amp; b</p>", false),
        mastodon::app::lib::plain_text_formatter::to_plain_text("<p>a &amp; b</p>", false)
    );
}

#[test]
fn url_for_preview_card_is_the_url() {
    assert_eq!(
        formatting_helper::url_for_preview_card("https://example.com/a"),
        "https://example.com/a"
    );
}
