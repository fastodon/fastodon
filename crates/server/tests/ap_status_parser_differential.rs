use mastodon::app::lib::activitypub_status_parser::{
    normalized_locale_name, ParserOptions, StatusParser,
};
use mastodon::app::lib::text_formatter::{Account, Context};
use mastodon::models::status::Visibility;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/ap_status_parser.json")).expect("valid JSON")
}

struct FixtureContext {
    tag_urls: Vec<(String, String)>,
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

    fn find_mention(&self, _username: &str, _domain: Option<&str>) -> Option<Account> {
        None
    }
}

fn options_from(entry: &Value) -> ParserOptions {
    let get = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
    ParserOptions {
        followers_collection: get("followers_collection"),
        following_collection: get("following_collection"),
        actor_uri: get("actor_uri"),
    }
}

fn ok_of(result: &Value) -> Option<&Value> {
    result.get("ok")
}

fn json_value(ok: &Value) -> &Value {
    assert_eq!(ok["type"], "json", "expected a plain JSON scalar: {ok}");
    &ok["value"]
}

fn text_value(ok: &Value) -> Option<String> {
    match ok["type"].as_str() {
        Some("symbol") | Some("json") => ok["value"].as_str().map(str::to_owned),
        _ => panic!("expected a symbol or string: {ok}"),
    }
}

fn time_value(ok: &Value) -> Option<String> {
    match ok["type"].as_str() {
        Some("time") => Some(ok["value"].as_str().unwrap().to_owned()),
        Some("json") => {
            assert!(ok["value"].is_null(), "expected nil or a time: {ok}");
            None
        }
        _ => panic!("expected a time: {ok}"),
    }
}

fn format_time(value: chrono::NaiveDateTime) -> String {
    let formatted = value.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string();
    formatted.strip_prefix('+').unwrap_or(&formatted).to_owned()
}

fn visibility_name(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public",
        Visibility::Unlisted => "unlisted",
        Visibility::Private => "private",
        Visibility::Direct => "direct",
        Visibility::Limited => "limited",
    }
}

const SUBSTRING_DIVERGENCES: usize = 14;

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 300, "corpus shrank: {}", cases.len());

    let context = FixtureContext {
        tag_urls: fixture["tag_urls"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, url)| (name.clone(), url.as_str().unwrap().to_owned()))
            .collect(),
    };

    let mut compared = 0usize;
    let mut survived_crashes = 0usize;
    let mut substring_divergences = 0usize;
    let mut substring_rows = 0usize;

    for (index, case) in cases.iter().enumerate() {
        let json: Value = serde_json::from_str(case["json"].as_str().unwrap()).unwrap();
        let object: Option<Value> = case["object"]
            .as_str()
            .map(|text| serde_json::from_str(text).unwrap());
        let options = options_from(&fixture["option_sets"][case["options"].as_str().unwrap()]);
        let substring = case["substring"].as_bool().unwrap();
        if substring {
            substring_rows += 1;
        }
        let parser = StatusParser::new(&json, object.as_ref(), &options);
        let results = &case["results"];
        let at = format!("case {index} ({} / {})", case["json"], case["options"]);

        let mut judge = |name: &str, actual: String, expected: Option<String>| match expected {
            None => survived_crashes += 1,
            Some(expected) if actual == expected => compared += 1,
            Some(expected) => {
                assert!(substring, "{at}: {name}: port={actual} ruby={expected}");
                substring_divergences += 1;
            }
        };

        let mut check = |name: &str, actual: Value| {
            let expected = ok_of(&results[name]).map(|ok| json_value(ok).to_string());
            judge(name, actual.to_string(), expected);
        };

        check("uri", parser.uri().map_or(Value::Null, Value::String));
        check("url", parser.url().map_or(Value::Null, Value::String));
        check("text", parser.text().cloned().unwrap_or(Value::Null));
        check(
            "spoiler_text",
            parser.spoiler_text().cloned().unwrap_or(Value::Null),
        );
        check("title", parser.title().cloned().unwrap_or(Value::Null));
        check("processed_text", parser.processed_text(&context));
        check("processed_spoiler_text", parser.processed_spoiler_text());
        check("reply", Value::Bool(parser.reply()));
        check("sensitive", parser.sensitive().clone());
        check(
            "favourites_count",
            parser.favourites_count().cloned().unwrap_or(Value::Null),
        );
        check(
            "reblogs_count",
            parser.reblogs_count().cloned().unwrap_or(Value::Null),
        );
        check("quote_policy", Value::from(parser.quote_policy()));
        check("quote", Value::Bool(parser.is_quote()));
        check("deleted_quote", Value::Bool(parser.deleted_quote()));
        check("quote_uri", parser.quote_uri().unwrap_or(Value::Null));
        check("legacy_quote", Value::Bool(parser.legacy_quote()));
        check(
            "quoted_object",
            parser.quoted_object().unwrap_or(Value::Null),
        );
        check(
            "quote_approval_uri",
            parser.quote_approval_uri().unwrap_or(Value::Null),
        );
        check(
            "converted_object_type",
            Value::Bool(parser.converted_object_type()),
        );

        judge(
            "visibility",
            visibility_name(parser.visibility()).to_owned(),
            ok_of(&results["visibility"]).map(|ok| text_value(ok).unwrap()),
        );

        judge(
            "language",
            format!("{:?}", parser.language()),
            ok_of(&results["language"]).map(|ok| format!("{:?}", text_value(ok))),
        );

        for (name, actual) in [
            ("created_at", parser.created_at()),
            ("edited_at", parser.edited_at()),
        ] {
            judge(
                name,
                format!("{:?}", actual.map(format_time)),
                ok_of(&results[name]).map(|ok| format!("{:?}", time_value(ok))),
            );
        }
    }

    assert!(compared > 6_000, "only {compared} comparisons");
    assert!(
        survived_crashes > 50,
        "only {survived_crashes} upstream crashes exercised"
    );
    assert!(substring_rows >= 10, "only {substring_rows} substring rows");
    assert_eq!(
        substring_divergences, SUBSTRING_DIVERGENCES,
        "the String#[] substring divergences moved"
    );
}

#[test]
fn the_normalized_locale_table_is_the_one_ruby_built() {
    let fixture = fixture();
    let table = fixture["normalized_locale_names"].as_object().unwrap();
    assert_eq!(table.len(), 214);

    for (downcased, original) in table {
        assert_eq!(
            normalized_locale_name(downcased),
            original.as_str(),
            "{downcased}"
        );
    }

    for absent in ["pt-br", "es-ar", "sr-latn", "zz", ""] {
        assert!(
            !table.contains_key(absent),
            "{absent} unexpectedly in SUPPORTED_LOCALES"
        );
        assert_eq!(normalized_locale_name(absent), None, "{absent}");
    }
}

#[test]
fn the_policy_flags_are_the_ones_ruby_declared() {
    let fixture = fixture();
    let flags = fixture["policy_flags"].as_object().unwrap();
    for (name, value) in mastodon::app::lib::interaction_policy::POLICY_FLAGS {
        assert_eq!(flags[name].as_u64(), Some(u64::from(value)), "{name}");
    }
    assert_eq!(
        flags.len(),
        mastodon::app::lib::interaction_policy::POLICY_FLAGS.len()
    );
}

#[test]
fn the_converted_types_are_the_ones_ruby_declared() {
    let fixture = fixture();
    let types: Vec<&str> = fixture["converted_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        mastodon::app::lib::activitypub_activity::CONVERTED_TYPES
    );
}

#[test]
fn upstream_still_reads_substrings_out_of_a_string_object() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();

    let find = |needle: &str, method: &str| {
        cases
            .iter()
            .find(|case| case["json"].as_str().unwrap().contains(needle))
            .and_then(|case| ok_of(&case["results"][method]).map(|ok| json_value(ok).clone()))
    };

    assert_eq!(find("an id string", "uri"), Some(Value::from("id")));
    assert_eq!(find("a quote here", "quote"), Some(Value::Bool(true)));
    assert_eq!(
        find("a quote here", "quoted_object"),
        Some(Value::from("quote"))
    );
    assert_eq!(
        find("automaticApprovalX", "quote_policy"),
        Some(Value::from(65_536))
    );
}
