use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::Write;

use chrono::NaiveDateTime;
use mastodon_core::custom_filter::{Keyword, SearchText};
use regex::Regex;
use scraper::Html;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomFilterRow {
    pub id: String,
    pub title: String,
    pub context: Vec<String>,
    pub expires_at: Option<NaiveDateTime>,
    pub filter_action: i64,
    pub keyword: String,
    pub whole_word: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FilterEntity {
    pub id: String,
    pub title: String,
    pub context: Vec<String>,
    pub expires_at: Option<NaiveDateTime>,
    pub filter_action: Option<&'static str>,
}

#[derive(Debug)]
pub struct CachedFilter {
    pub filter: FilterEntity,
    pub matchers: Vec<Keyword>,
}

#[derive(Debug)]
pub struct CachedFilters {
    entries: Vec<CachedFilter>,
}

impl CachedFilters {
    pub fn values(&self) -> impl Iterator<Item = &CachedFilter> {
        self.entries.iter()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FilterResult<'a> {
    filter: &'a FilterEntity,
    keyword_match: String,
}

fn filter_action_name(action: i64) -> Option<&'static str> {
    match action {
        0 => Some("warn"),
        1 => Some("hide"),
        2 => Some("blur"),
        _ => None,
    }
}

fn ecmascript_array_index(value: &str) -> Option<u32> {
    if value.is_empty()
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }

    let index = value.parse::<u32>().ok()?;
    (index != u32::MAX).then_some(index)
}

fn compare_filter_ids(left: &str, right: &str) -> Ordering {
    match (ecmascript_array_index(left), ecmascript_array_index(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

pub fn build_cached_filters(rows: &[CustomFilterRow]) -> CachedFilters {
    let mut positions: HashMap<&str, usize> = HashMap::new();
    let mut entries: Vec<CachedFilter> = Vec::new();

    for row in rows {
        if let Some(&position) = positions.get(row.id.as_str()) {
            entries[position]
                .matchers
                .push(Keyword::new(&row.keyword, row.whole_word));
            continue;
        }

        positions.insert(row.id.as_str(), entries.len());
        entries.push(CachedFilter {
            filter: FilterEntity {
                id: row.id.clone(),
                title: row.title.clone(),
                context: row.context.clone(),
                expires_at: row.expires_at,
                filter_action: filter_action_name(row.filter_action),
            },
            matchers: vec![Keyword::new(&row.keyword, row.whole_word)],
        });
    }

    entries.sort_by(|left, right| compare_filter_ids(&left.filter.id, &right.filter.id));
    CachedFilters { entries }
}

fn push_joined_value(output: &mut String, value: Option<&Value>) {
    output.push_str("\n\n");

    match value {
        None | Some(Value::Null) => {}
        Some(Value::String(string)) => output.push_str(string),
        Some(other) => write!(output, "{other}").expect("writing to a string succeeds"),
    }
}

fn br_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<br\s*/?>").expect("br regex is valid"))
}

fn searchable_content(status: &Value) -> String {
    let mut joined = String::new();
    if let Some(Value::String(text)) = status.get("spoiler_text") {
        joined.push_str(text);
    }
    joined.push_str("\n\n");
    match status.get("content") {
        None | Some(Value::Null) => {}
        Some(Value::String(string)) => joined.push_str(string),
        Some(other) => write!(joined, "{other}").expect("writing to a string succeeds"),
    }

    if let Some(options) = status
        .get("poll")
        .and_then(|poll| poll.get("options"))
        .and_then(Value::as_array)
    {
        for option in options {
            push_joined_value(&mut joined, option.get("title"));
        }
    }

    if let Some(attachments) = status.get("media_attachments").and_then(Value::as_array) {
        for attachment in attachments {
            push_joined_value(&mut joined, attachment.get("description"));
        }
    }

    if br_regex().is_match(&joined) {
        joined = br_regex().replace_all(&joined, "\n").into_owned();
    }
    if joined.contains("</p><p>") {
        joined = joined.replace("</p><p>", "\n\n");
    }
    joined
}

fn text_content(html: &str) -> String {
    let fragment = Html::parse_fragment(html);
    fragment
        .tree
        .root()
        .descendants()
        .filter_map(|node| match node.value() {
            scraper::node::Node::Text(text) => Some(&**text),
            _ => None,
        })
        .collect()
}

pub(crate) fn apply_filters<'a>(
    cached_filters: &'a CachedFilters,
    status: &Value,
    now: NaiveDateTime,
) -> Vec<FilterResult<'a>> {
    if cached_filters.entries.is_empty() {
        return Vec::new();
    }
    let searchable_text_content = text_content(&searchable_content(status));

    if searchable_text_content.is_empty() {
        return Vec::new();
    }

    let searchable_text = SearchText::new(&searchable_text_content);

    cached_filters
        .values()
        .filter(|cached| !matches!(cached.filter.expires_at, Some(expires_at) if expires_at < now))
        .filter_map(|cached| {
            cached
                .matchers
                .iter()
                .filter_map(|keyword| keyword.find_range_in(&searchable_text))
                .min_by_key(|(start, _)| *start)
                .map(|(start, end)| FilterResult {
                    filter: &cached.filter,
                    keyword_match: searchable_text.text_in_range(start, end),
                })
        })
        .collect()
}

fn iso_8601(timestamp: NaiveDateTime) -> String {
    timestamp.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

impl FilterEntity {
    fn to_json(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "title": self.title,
            "context": self.context,
            "expires_at": self.expires_at.map(iso_8601),
            "filter_action": self.filter_action,
        })
    }
}

impl FilterResult<'_> {
    fn to_json(&self) -> Value {
        serde_json::json!({
            "filter": self.filter.to_json(),
            "keyword_matches": [self.keyword_match.as_str()],
            "status_matches": null,
        })
    }
}

pub(crate) fn payload_with_filter_results(
    mut payload: Value,
    results: &[FilterResult<'_>],
) -> Value {
    let filtered = Value::Array(results.iter().map(FilterResult::to_json).collect());

    match payload.as_object_mut() {
        Some(object) => {
            object.insert("filtered".to_string(), filtered);
            payload
        }
        None => serde_json::json!({ "filtered": filtered }),
    }
}

pub fn filtered_by_feed_settings(status: &Value, filter_local: bool, filter_remote: bool) -> bool {
    let username = status.pointer("/account/username").and_then(Value::as_str);
    let acct = status.pointer("/account/acct").and_then(Value::as_str);
    let local_payload = username == acct;

    if local_payload {
        filter_local
    } else {
        filter_remote
    }
}

pub fn filtered_by_language(status: &Value, chosen_languages: Option<&[String]>) -> bool {
    let Some(chosen_languages) = chosen_languages else {
        return false;
    };

    let language = status.get("language").and_then(Value::as_str);

    match language {
        Some(language) => !chosen_languages.iter().any(|chosen| chosen == language),
        None => true,
    }
}

pub fn target_account_ids(status: &Value) -> Vec<String> {
    let mut ids = Vec::new();

    if let Some(id) = status.pointer("/account/id").and_then(Value::as_str) {
        ids.push(id.to_string());
    }

    if let Some(mentions) = status.get("mentions").and_then(Value::as_array) {
        ids.extend(
            mentions
                .iter()
                .filter_map(|mention| mention.get("id").and_then(Value::as_str))
                .map(String::from),
        );
    }

    ids
}

pub fn account_domain(status: &Value) -> Option<String> {
    status
        .pointer("/account/acct")
        .and_then(Value::as_str)
        .and_then(|acct| acct.split('@').nth(1))
        .filter(|domain| !domain.is_empty())
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn now() -> NaiveDateTime {
        chrono::Utc::now().naive_utc()
    }

    fn row(id: &str, keyword: &str, whole_word: bool) -> CustomFilterRow {
        CustomFilterRow {
            id: id.to_string(),
            title: format!("filter {id}"),
            context: vec!["home".to_string()],
            expires_at: None,
            filter_action: 0,
            keyword: keyword.to_string(),
            whole_word,
        }
    }

    fn status_with(content: &str) -> Value {
        json!({
            "id": "1",
            "content": content,
            "media_attachments": [],
            "account": { "id": "9", "username": "alice", "acct": "alice" },
            "mentions": [],
        })
    }

    fn js_matches(keyword: &str, whole_word: bool, text: &str) -> bool {
        const SPECIAL: &str = ".*+?^${}()|[]\\";
        let mut expr = String::new();
        for c in keyword.chars() {
            if SPECIAL.contains(c) {
                expr.push('\\');
            }
            expr.push(c);
        }

        let is_js_word = |c: char| c.is_ascii_alphanumeric() || c == '_';

        if whole_word {
            if expr.chars().next().is_some_and(is_js_word) {
                expr = format!("(?-u:\\b){expr}");
            }
            if expr.chars().last().is_some_and(is_js_word) {
                expr = format!("{expr}(?-u:\\b)");
            }
        }

        regex::Regex::new(&format!("(?i){expr}"))
            .expect("the JS pattern compiles")
            .is_match(text)
    }

    fn rails_matches(keyword: &str, whole_word: bool, text: &str) -> bool {
        Keyword::new(keyword, whole_word).matches(text)
    }

    #[test]
    fn non_ascii_keywords_are_now_anchored_like_rails() {
        for (keyword, text) in [("кот", "котёнок"), ("日本", "日本語"), ("café", "cafés")]
        {
            assert!(
                !rails_matches(keyword, true, text),
                "{keyword:?} must not match {text:?} — Rails anchors it"
            );
            assert!(
                js_matches(keyword, true, text),
                "the JS is expected to still match {keyword:?} in {text:?}"
            );
        }

        for (keyword, text) in [("кот", "кот дома"), ("日本", "日本 です")] {
            assert!(rails_matches(keyword, true, text));
        }
    }

    #[test]
    fn full_case_folding_now_matches_like_rails() {
        assert!(rails_matches("ss", false, "straße"));
        assert!(!js_matches("ss", false, "straße"));

        assert!(rails_matches("ß", false, "STRASSE"));
        assert!(!js_matches("ß", false, "STRASSE"));
    }

    #[test]
    fn ascii_behaviour_is_unchanged() {
        for (keyword, whole_word, text) in [
            ("spoiler", true, "a spoiler here"),
            ("spoiler", true, "spoilers"),
            ("spoiler", false, "spoilers"),
            (".hidden", true, "a.hidden"),
            ("word!", true, "word! here"),
            ("caf", true, "cafe"),
        ] {
            assert_eq!(
                rails_matches(keyword, whole_word, text),
                js_matches(keyword, whole_word, text),
                "{keyword:?} (whole_word={whole_word}) against {text:?}"
            );
        }
    }

    #[test]
    fn groups_rows_by_filter_id() {
        let rows = vec![
            row("1", "first", false),
            row("1", "second", true),
            row("2", "other", false),
        ];
        let cache = build_cached_filters(&rows);

        let mut cached = cache.values();
        let first = cached.next().unwrap();
        let second = cached.next().unwrap();
        assert!(cached.next().is_none());
        assert_eq!(first.filter.id, "1");
        assert_eq!(
            first.matchers,
            vec![Keyword::new("first", false), Keyword::new("second", true)]
        );
        assert_eq!(second.filter.id, "2");
        assert_eq!(second.matchers, vec![Keyword::new("other", false)]);
    }

    #[test]
    fn filter_order_matches_ecmascript_object_keys() {
        let rows = [
            row("10", "ten", false),
            row("4294967295", "first non-index", false),
            row("2", "two", false),
            row("4294967296", "second non-index", false),
        ];
        let cache = build_cached_filters(&rows);
        let ids: Vec<&str> = cache
            .values()
            .map(|cached| cached.filter.id.as_str())
            .collect();

        assert_eq!(ids, ["2", "10", "4294967295", "4294967296"]);
    }

    #[test]
    fn maps_the_action_enum() {
        assert_eq!(filter_action_name(0), Some("warn"));
        assert_eq!(filter_action_name(1), Some("hide"));
        assert_eq!(filter_action_name(2), Some("blur"));
        assert_eq!(filter_action_name(3), None);
    }

    #[test]
    fn builds_searchable_content() {
        let status = json!({
            "spoiler_text": "cw",
            "content": "<p>hello</p>",
            "media_attachments": [{ "description": "a photo" }],
        });
        assert_eq!(searchable_content(&status), "cw\n\n<p>hello</p>\n\na photo");
    }

    #[test]
    fn includes_poll_options() {
        let status = json!({
            "spoiler_text": "",
            "content": "vote",
            "poll": { "options": [{ "title": "yes" }, { "title": "no" }] },
            "media_attachments": [],
        });
        assert_eq!(searchable_content(&status), "\n\nvote\n\nyes\n\nno");
    }

    #[test]
    fn null_descriptions_become_empty_strings() {
        let status = json!({
            "content": "x",
            "media_attachments": [{ "description": null }],
        });
        assert_eq!(searchable_content(&status), "\n\nx\n\n");
    }

    #[test]
    fn converts_html_line_breaks() {
        let status = json!({
            "content": "a<br>b<br />c</p><p>d",
            "media_attachments": [],
        });
        assert_eq!(searchable_content(&status), "\n\na\nb\nc\n\nd");
    }

    #[test]
    fn br_replacement_is_case_sensitive() {
        let status = json!({ "content": "a<BR>b", "media_attachments": [] });
        assert_eq!(searchable_content(&status), "\n\na<BR>b");
    }

    #[test]
    fn extracts_text_content_from_html() {
        assert_eq!(text_content("<p>hello <b>world</b></p>"), "hello world");
        assert_eq!(text_content("plain"), "plain");
        assert_eq!(text_content("<p>a</p><p>b</p>"), "ab");
        assert_eq!(text_content("caf&eacute; &amp; bar"), "café & bar");
        assert_eq!(text_content("<a href=\"#\">link</a>"), "link");
    }

    #[test]
    fn matches_filters_against_text_not_markup() {
        let rows = vec![row("1", "href", false)];
        let cache = build_cached_filters(&rows);
        let status = status_with("<a href=\"https://example.com\">hi</a>");

        assert!(apply_filters(&cache, &status, now()).is_empty());
    }

    #[test]
    fn produces_filter_results_for_matches() {
        let rows = vec![row("1", "spoiler", false)];
        let cache = build_cached_filters(&rows);
        let status = status_with("<p>a big Spoiler here</p>");

        let results = apply_filters(&cache, &status, now());
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].keyword_match, "Spoiler");
        assert_eq!(results[0].filter.filter_action, Some("warn"));
    }

    #[test]
    fn skips_expired_filters() {
        let now = now();
        let mut expired = row("1", "spoiler", false);
        expired.expires_at = Some(now - chrono::Duration::hours(1));
        let cache = build_cached_filters(&[expired]);

        assert!(apply_filters(&cache, &status_with("spoiler"), now).is_empty());

        let mut active = row("1", "spoiler", false);
        active.expires_at = Some(now + chrono::Duration::hours(1));
        let cache = build_cached_filters(&[active]);
        assert_eq!(apply_filters(&cache, &status_with("spoiler"), now).len(), 1);
    }

    #[test]
    fn empty_text_content_matches_nothing() {
        let cache = build_cached_filters(&[row("1", "x", false)]);
        let status = json!({ "content": "", "media_attachments": [], "spoiler_text": "" });
        assert!(apply_filters(&cache, &status, now()).is_empty());
    }

    #[test]
    fn appends_filtered_without_disturbing_key_order() {
        let status = json!({ "id": "1", "content": "spoiler", "media_attachments": [] });
        let cache = build_cached_filters(&[row("1", "spoiler", false)]);
        let results = apply_filters(&cache, &status, now());

        let payload = payload_with_filter_results(status, &results);
        let serialized = payload.to_string();

        assert!(
            serialized.starts_with(r#"{"id":"1","content":"spoiler""#),
            "unexpected order: {serialized}"
        );
        assert!(serialized.contains(r#""filtered":[{"filter":{"id":"1""#));
        assert_eq!(payload["filtered"][0]["keyword_matches"][0], "spoiler");
        assert_eq!(payload["filtered"][0]["status_matches"], Value::Null);
    }

    #[test]
    fn an_unmatched_status_gets_an_empty_filtered_array() {
        let status = json!({ "id": "1", "content": "hello", "media_attachments": [] });
        let cache = build_cached_filters(&[row("1", "spoiler", false)]);
        let results = apply_filters(&cache, &status, now());

        let payload = payload_with_filter_results(status, &results);
        assert_eq!(payload["filtered"], json!([]));
    }

    #[test]
    fn serializes_expiry_like_a_js_date() {
        let expires_at = chrono::NaiveDate::from_ymd_opt(2026, 1, 2)
            .unwrap()
            .and_hms_milli_opt(3, 4, 5, 678)
            .unwrap();
        assert_eq!(iso_8601(expires_at), "2026-01-02T03:04:05.678Z");

        let mut expiring = row("1", "x", false);
        expiring.expires_at = Some(expires_at);
        let cache = build_cached_filters(&[expiring]);
        let entity = &cache.values().next().unwrap().filter;
        assert_eq!(entity.to_json()["expires_at"], "2026-01-02T03:04:05.678Z");
    }

    #[test]
    fn a_null_expiry_serializes_as_null() {
        let cache = build_cached_filters(&[row("1", "x", false)]);
        let entity = &cache.values().next().unwrap().filter;
        assert_eq!(entity.to_json()["expires_at"], Value::Null);
    }

    #[test]
    fn feed_settings_distinguish_local_from_remote() {
        let local = json!({ "account": { "username": "alice", "acct": "alice" } });
        let remote = json!({ "account": { "username": "bob", "acct": "bob@example.com" } });

        assert!(filtered_by_feed_settings(&local, true, false));
        assert!(!filtered_by_feed_settings(&local, false, true));
        assert!(filtered_by_feed_settings(&remote, false, true));
        assert!(!filtered_by_feed_settings(&remote, true, false));
    }

    #[test]
    fn language_filtering_is_skipped_without_chosen_languages() {
        let status = json!({ "language": "fr" });
        assert!(!filtered_by_language(&status, None));
    }

    #[test]
    fn language_filtering_drops_unchosen_languages() {
        let status = json!({ "language": "fr" });
        let chosen = vec!["en".to_string(), "de".to_string()];
        assert!(filtered_by_language(&status, Some(&chosen)));

        let chosen = vec!["en".to_string(), "fr".to_string()];
        assert!(!filtered_by_language(&status, Some(&chosen)));
    }

    #[test]
    fn a_null_language_is_filtered_when_languages_are_chosen() {
        let status = json!({ "language": null });
        let chosen = vec!["en".to_string()];
        assert!(filtered_by_language(&status, Some(&chosen)));
    }

    #[test]
    fn collects_target_account_ids() {
        let status = json!({
            "account": { "id": "1" },
            "mentions": [{ "id": "2" }, { "id": "3" }],
        });
        assert_eq!(target_account_ids(&status), vec!["1", "2", "3"]);
    }

    #[test]
    fn extracts_the_account_domain() {
        let remote = json!({ "account": { "acct": "bob@example.com" } });
        assert_eq!(account_domain(&remote).as_deref(), Some("example.com"));

        let local = json!({ "account": { "acct": "alice" } });
        assert_eq!(account_domain(&local), None);
    }
}
