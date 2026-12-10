use crate::vendor::ruby_json::truthy;
use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::{
    as_array, blank, equals_or_includes_any, unsupported_uri_scheme, value_or_id,
};
use crate::app::lib::activitypub_activity::{self, CONVERTED_TYPES};
use crate::app::lib::activitypub_tag_manager;
use crate::app::lib::interaction_policy::POLICY_FLAGS;
use crate::app::lib::text_formatter::{Context, Options as TextOptions};
use crate::models::status::Visibility;

pub const QUOTE_KEYS: [&str; 4] = ["quote", "_misskey_quote", "quoteUrl", "quoteUri"];

const PUBLIC_SPELLINGS: [&str; 3] = [
    "as:Public",
    "Public",
    "https://www.w3.org/ns/activitystreams#Public",
];

#[derive(Debug, Clone, Default)]
pub struct ParserOptions {
    pub followers_collection: Option<String>,
    pub following_collection: Option<String>,
    pub actor_uri: Option<String>,
}

pub struct StatusParser<'a> {
    json: &'a Value,
    object: &'a Value,
    options: &'a ParserOptions,
}

impl<'a> StatusParser<'a> {
    pub fn new(json: &'a Value, object: Option<&'a Value>, options: &'a ParserOptions) -> Self {
        let object = object
            .filter(|value| truthy(value))
            .or_else(|| json.get("object").filter(|value| truthy(value)))
            .unwrap_or(json);

        Self {
            json,
            object,
            options,
        }
    }

    pub fn object(&self) -> &'a Value {
        self.object
    }

    fn field(&self, key: &str) -> &'a Value {
        match self.object {
            Value::Object(map) => map.get(key).unwrap_or(&Value::Null),
            _ => &Value::Null,
        }
    }

    pub fn uri(&self) -> Option<String> {
        let Value::String(id) = self.field("id") else {
            return None;
        };

        if !id.starts_with("bear:") {
            return Some(id.clone());
        }

        if crate::vendor::addressable_uri::Uri::parse(id.as_bytes()).is_err() {
            return Some(id.clone());
        }

        activitypub_activity::uri_from_bearcap(Some(id))
    }

    pub fn url(&self) -> Option<String> {
        let raw = self.field("url");
        if blank(raw) {
            return None;
        }

        let Value::String(href) =
            crate::app::helpers::json_ld_helper::url_to_href(raw, Some("text/html"))
        else {
            return None;
        };

        (!unsupported_uri_scheme(Some(&href))).then_some(href)
    }

    pub fn text(&self) -> Option<&'a Value> {
        let content = self.field("content");
        if !blank(content) {
            return Some(content);
        }
        self.first_map_value("contentMap")
    }

    pub fn processed_text(&self, context: &dyn Context) -> Value {
        if !self.converted_object_type() {
            return match self.text() {
                Some(text) if truthy(text) => text.clone(),
                _ => Value::String(String::new()),
            };
        }

        let mut parts: Vec<String> = Vec::new();

        if let Some(title) = self.title().filter(|title| !blank(title)) {
            parts.push(format!(
                "<h2>{}</h2>",
                crate::vendor::json_ld::context::json_to_string(title)
            ));
        }

        if let Some(spoiler) = self.spoiler_text().filter(|spoiler| !blank(spoiler)) {
            parts.push(crate::vendor::json_ld::context::json_to_string(spoiler));
        }

        let target = self.url().or_else(|| self.uri()).unwrap_or_default();
        parts.push(
            crate::app::helpers::formatting_helper::linkify(&target, TextOptions::new(), context)
                .into_string(),
        );

        Value::String(parts.join("\n\n"))
    }

    pub fn spoiler_text(&self) -> Option<&'a Value> {
        let summary = self.field("summary");
        if !blank(summary) {
            return Some(summary);
        }
        self.first_map_value("summaryMap")
    }

    pub fn processed_spoiler_text(&self) -> Value {
        if self.converted_object_type() {
            return Value::String(String::new());
        }
        match self.spoiler_text() {
            Some(spoiler) if truthy(spoiler) => spoiler.clone(),
            _ => Value::String(String::new()),
        }
    }

    pub fn title(&self) -> Option<&'a Value> {
        let name = self.field("name");
        if !blank(name) {
            return Some(name);
        }
        self.first_map_value("nameMap")
    }

    pub fn created_at(&self) -> Option<NaiveDateTime> {
        let parsed = self.parse_time("published")?;
        (0..=9999)
            .contains(&chrono::Datelike::year(&parsed))
            .then_some(parsed)
    }

    pub fn edited_at(&self) -> Option<NaiveDateTime> {
        self.parse_time("updated")
    }

    fn parse_time(&self, key: &str) -> Option<NaiveDateTime> {
        match self.field(key) {
            Value::String(text) => crate::vendor::ruby_datetime::parse_activitypub_datetime(text),
            _ => None,
        }
    }

    pub fn reply(&self) -> bool {
        !blank(self.field("inReplyTo"))
    }

    pub fn sensitive(&self) -> &'a Value {
        self.field("sensitive")
    }

    pub fn visibility(&self) -> Visibility {
        let public = |uri: &Value| match uri {
            Value::String(text) => activitypub_tag_manager::public_collection(Some(text)),
            _ => false,
        };

        if self.audience("to").iter().any(public) {
            Visibility::Public
        } else if self.audience("cc").iter().any(public) {
            Visibility::Unlisted
        } else if self
            .audience("to")
            .iter()
            .any(|uri| matches_option(uri, self.options.followers_collection.as_deref()))
        {
            Visibility::Private
        } else {
            Visibility::Direct
        }
    }

    fn audience(&self, key: &str) -> Vec<Value> {
        let from_object = self.field(key);
        let source = if truthy(from_object) {
            from_object
        } else {
            self.json.get(key).unwrap_or(&Value::Null)
        };

        as_array(source).iter().filter_map(value_or_id).collect()
    }

    pub fn language(&self) -> Option<String> {
        let lang = self.raw_language_code()?;
        if is_blank(lang) {
            return None;
        }

        let folded = crate::vendor::ruby_string::downcase(lang);
        Some(
            normalized_locale_name(&folded)
                .map(str::to_owned)
                .unwrap_or_else(|| lang.to_owned()),
        )
    }

    fn raw_language_code(&self) -> Option<&'a str> {
        for key in ["contentMap", "nameMap", "summaryMap"] {
            if let Some(name) = self.first_map_key(key) {
                return Some(name);
            }
        }
        None
    }

    pub fn favourites_count(&self) -> Option<&'a Value> {
        self.collection_total("likes")
    }

    pub fn reblogs_count(&self) -> Option<&'a Value> {
        self.collection_total("shares")
    }

    fn collection_total(&self, key: &str) -> Option<&'a Value> {
        match self.field(key) {
            Value::Object(map) => Some(map.get("totalItems").unwrap_or(&Value::Null)),
            _ => None,
        }
    }

    pub fn quote_policy(&self) -> i64 {
        let Value::Object(policy) = self.dig_can_quote() else {
            return 0;
        };

        let automatic =
            self.quote_subpolicy(policy.get("automaticApproval").unwrap_or(&Value::Null));
        let manual = self.quote_subpolicy(policy.get("manualApproval").unwrap_or(&Value::Null));

        (automatic << 16) | manual
    }

    fn dig_can_quote(&self) -> &'a Value {
        match self.field("interactionPolicy") {
            Value::Object(map) => map.get("canQuote").unwrap_or(&Value::Null),
            _ => &Value::Null,
        }
    }

    fn quote_subpolicy(&self, subpolicy: &Value) -> i64 {
        let [unsupported, public, followers, following, _disabled] =
            POLICY_FLAGS.map(|(_, flag)| i64::from(flag));

        let mut allowed: Vec<Value> = Vec::new();
        for actor in as_array(subpolicy) {
            if !allowed.contains(&actor) {
                allowed.push(actor);
            }
        }

        let mut flags = 0;

        for spelling in PUBLIC_SPELLINGS {
            if delete_all(&mut allowed, &Value::String(spelling.to_owned())) {
                flags |= public;
                break;
            }
        }

        if delete_option(&mut allowed, self.options.followers_collection.as_deref()) {
            flags |= followers;
        }

        if delete_option(&mut allowed, self.options.following_collection.as_deref()) {
            flags |= following;
        }

        delete_option(&mut allowed, self.options.actor_uri.as_deref());

        if !allowed.is_empty() {
            flags |= unsupported;
        }

        flags
    }

    pub fn is_quote(&self) -> bool {
        QUOTE_KEYS.iter().any(|key| !blank(self.field(key)))
    }

    pub fn deleted_quote(&self) -> bool {
        match self.field("quote") {
            Value::Object(map) => map.get("type") == Some(&Value::String("Tombstone".to_owned())),
            _ => false,
        }
    }

    pub fn quote_uri(&self) -> Option<Value> {
        QUOTE_KEYS.iter().find_map(|key| {
            let first = as_array(self.field(key)).into_iter().next()?;
            value_or_id(&first).filter(truthy)
        })
    }

    pub fn legacy_quote(&self) -> bool {
        match self.object {
            Value::Object(map) => !map.contains_key("quote"),
            _ => false,
        }
    }

    pub fn quoted_object(&self) -> Option<Value> {
        as_array(self.field("quote")).into_iter().next()
    }

    pub fn quote_approval_uri(&self) -> Option<Value> {
        as_array(self.field("quoteAuthorization"))
            .into_iter()
            .next()
    }

    pub fn converted_object_type(&self) -> bool {
        let needles: Vec<Value> = CONVERTED_TYPES
            .iter()
            .map(|name| Value::String((*name).to_owned()))
            .collect();
        equals_or_includes_any(self.field("type"), &needles)
    }

    fn language_map(&self, key: &str) -> Option<&'a serde_json::Map<String, Value>> {
        match self.field(key) {
            Value::Object(map) if !map.is_empty() => Some(map),
            _ => None,
        }
    }

    fn first_map_value(&self, key: &str) -> Option<&'a Value> {
        self.language_map(key)?.values().next()
    }

    fn first_map_key(&self, key: &str) -> Option<&'a str> {
        self.language_map(key)?.keys().next().map(String::as_str)
    }
}

fn delete_all(actors: &mut Vec<Value>, needle: &Value) -> bool {
    let before = actors.len();
    actors.retain(|actor| actor != needle);
    before != actors.len()
}

fn delete_option(actors: &mut Vec<Value>, option: Option<&str>) -> bool {
    let needle = match option {
        Some(uri) => Value::String(uri.to_owned()),
        None => Value::Null,
    };
    delete_all(actors, &needle) && truthy(&needle)
}

fn matches_option(value: &Value, option: Option<&str>) -> bool {
    match (value, option) {
        (Value::String(text), Some(uri)) => text == uri,
        (Value::Null, None) => true,
        _ => false,
    }
}

pub fn normalized_locale_name(downcased: &str) -> Option<&'static str> {
    static TABLE: std::sync::OnceLock<Vec<(String, &'static str)>> = std::sync::OnceLock::new();

    TABLE
        .get_or_init(|| {
            let mut table: Vec<(String, &'static str)> = Vec::new();
            for (name, _) in crate::app::helpers::languages_helper::supported_locales() {
                let key = crate::vendor::ruby_string::downcase(name);
                let leaked: &'static str = Box::leak(name.clone().into_boxed_str());
                match table.iter_mut().find(|(existing, _)| *existing == key) {
                    Some(entry) => entry.1 = leaked,
                    None => table.push((key, leaked)),
                }
            }
            table
        })
        .iter()
        .find(|(key, _)| key == downcased)
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct NoContext;

    impl Context for NoContext {
        fn tag_url(&self, hashtag: &str) -> String {
            format!("https://cb6e6126.ngrok.io/tags/{hashtag}")
        }
        fn is_local_domain(&self, domain: Option<&str>) -> bool {
            domain.is_none()
        }
        fn find_mention(
            &self,
            _username: &str,
            _domain: Option<&str>,
        ) -> Option<crate::app::lib::text_formatter::Account> {
            None
        }
    }

    fn opts() -> ParserOptions {
        ParserOptions {
            followers_collection: Some("https://ex/f".to_owned()),
            following_collection: Some("https://ex/g".to_owned()),
            actor_uri: Some("https://ex/a".to_owned()),
        }
    }

    fn parser<'a>(json: &'a Value, options: &'a ParserOptions) -> StatusParser<'a> {
        StatusParser::new(json, None, options)
    }

    #[test]
    fn object_falls_through_falsey_links() {
        let options = ParserOptions::default();
        let json = json!({ "object": false, "content": "root" });
        assert_eq!(parser(&json, &options).text(), Some(&json!("root")));

        let json = json!({ "object": { "content": "nested" }, "content": "root" });
        assert_eq!(parser(&json, &options).text(), Some(&json!("nested")));

        let json = json!({ "object": { "content": "nested" } });
        let override_object = json!({ "content": "supplied" });
        let p = StatusParser::new(&json, Some(&override_object), &options);
        assert_eq!(p.text(), Some(&json!("supplied")));
    }

    #[test]
    fn a_non_string_id_is_no_uri_rather_than_a_crash() {
        let options = opts();
        assert_eq!(parser(&json!({ "id": 5 }), &options).uri(), None);
        assert_eq!(parser(&json!({ "id": { "a": 1 } }), &options).uri(), None);
        assert_eq!(parser(&json!({}), &options).uri(), None);

        let json = json!({ "object": "an id string" });
        assert_eq!(parser(&json, &options).uri(), None);
    }

    #[test]
    fn a_bearcap_without_a_query_is_no_uri_rather_than_a_crash() {
        let options = opts();
        assert_eq!(parser(&json!({ "id": "bear:" }), &options).uri(), None);
        assert_eq!(
            parser(&json!({ "id": "bear:#f?u=x" }), &options).uri(),
            None
        );
        assert_eq!(
            parser(&json!({ "id": "bear:?u=https://x/1" }), &options).uri(),
            Some("https://x/1".to_owned())
        );
        assert_eq!(parser(&json!({ "id": "bear:?u" }), &options).uri(), None);
        assert_eq!(
            parser(&json!({ "id": "bear:?u=a+b" }), &options).uri(),
            Some("a+b".to_owned())
        );
    }

    #[test]
    fn an_unparseable_bearcap_returns_the_raw_id() {
        let options = opts();
        assert_eq!(
            parser(&json!({ "id": "bear://h:port?u=x" }), &options).uri(),
            Some("bear://h:port?u=x".to_owned())
        );
    }

    #[test]
    fn url_takes_the_html_link_and_rejects_other_schemes() {
        let options = opts();
        assert_eq!(
            parser(
                &json!({ "url": [{ "href": "https://x/1", "mimeType": "text/html" }] }),
                &options
            )
            .url(),
            Some("https://x/1".to_owned())
        );
        assert_eq!(
            parser(
                &json!({ "url": [{ "href": "https://x/1", "mimeType": "image/png" }] }),
                &options
            )
            .url(),
            None
        );
        assert_eq!(parser(&json!({ "url": "ftp://x/1" }), &options).url(), None);
        assert_eq!(
            parser(&json!({ "url": "HTTPS://x/1" }), &options).url(),
            None
        );
        assert_eq!(parser(&json!({ "url": 5 }), &options).url(), None);
        assert_eq!(
            parser(&json!({ "url": { "href": 5 } }), &options).url(),
            None
        );
        assert_eq!(
            parser(
                &json!({ "url": [null, { "href": "https://x/1" }] }),
                &options
            )
            .url(),
            None
        );
    }

    #[test]
    fn timestamps_fail_closed_on_a_non_string() {
        let options = opts();
        assert_eq!(
            parser(&json!({ "published": 5 }), &options).created_at(),
            None
        );
        assert_eq!(parser(&json!({ "updated": 5 }), &options).edited_at(), None);
        assert_eq!(
            parser(&json!({ "published": "garbage" }), &options).created_at(),
            None
        );
    }

    #[test]
    fn created_at_rejects_a_year_past_9999_but_edited_at_keeps_it() {
        let options = opts();
        let json =
            json!({ "published": "10000-01-01T00:00:00Z", "updated": "10000-01-01T00:00:00Z" });
        assert_eq!(parser(&json, &options).created_at(), None);

        let json = json!({ "published": "9999-12-31T23:59:59Z" });
        assert_eq!(
            parser(&json, &options).created_at().unwrap().to_string(),
            "9999-12-31 23:59:59"
        );
    }

    #[test]
    fn visibility_walks_to_then_cc_then_followers() {
        let options = opts();
        assert_eq!(
            parser(
                &json!({ "to": "https://www.w3.org/ns/activitystreams#Public" }),
                &options
            )
            .visibility(),
            Visibility::Public
        );
        assert_eq!(
            parser(&json!({ "cc": ["as:Public"] }), &options).visibility(),
            Visibility::Unlisted
        );
        assert_eq!(
            parser(&json!({ "to": ["https://ex/f"] }), &options).visibility(),
            Visibility::Private
        );
        assert_eq!(
            parser(&json!({}), &options).visibility(),
            Visibility::Direct
        );
        assert_eq!(
            parser(&json!({ "to": [5], "cc": ["as:Public"] }), &options).visibility(),
            Visibility::Unlisted
        );
    }

    #[test]
    fn the_audience_falls_back_to_the_activity_for_a_falsey_object_value() {
        let options = opts();
        assert_eq!(
            parser(
                &json!({ "to": ["as:Public"], "object": { "to": [] } }),
                &options
            )
            .visibility(),
            Visibility::Direct
        );
        assert_eq!(
            parser(
                &json!({ "to": ["as:Public"], "object": { "to": false } }),
                &options
            )
            .visibility(),
            Visibility::Public
        );
        assert_eq!(
            parser(
                &json!({ "to": ["as:Public"], "object": { "content": "x" } }),
                &options
            )
            .visibility(),
            Visibility::Public
        );
    }

    #[test]
    fn a_null_audience_entry_matches_an_absent_followers_collection() {
        let options = ParserOptions::default();
        assert_eq!(
            parser(&json!({ "to": [null] }), &options).visibility(),
            Visibility::Private
        );
    }

    #[test]
    fn language_normalizes_case_but_only_for_supported_locales() {
        let options = opts();
        assert_eq!(
            parser(&json!({ "contentMap": { "EN": "hi" } }), &options).language(),
            Some("en".to_owned())
        );
        assert_eq!(
            parser(&json!({ "contentMap": { "zh-cn": "hi" } }), &options).language(),
            Some("zh-CN".to_owned())
        );
        assert_eq!(
            parser(&json!({ "contentMap": { "PT-BR": "hi" } }), &options).language(),
            Some("PT-BR".to_owned())
        );
        assert_eq!(
            parser(&json!({ "contentMap": { "zz": "hi" } }), &options).language(),
            Some("zz".to_owned())
        );
        assert_eq!(
            parser(&json!({ "contentMap": { "": "hi" } }), &options).language(),
            None
        );
        assert_eq!(
            parser(
                &json!({ "contentMap": {}, "nameMap": { "DE": "x" } }),
                &options
            )
            .language(),
            Some("de".to_owned())
        );
    }

    #[test]
    fn quote_policy_packs_automatic_above_manual() {
        let options = opts();
        let json = json!({ "interactionPolicy": { "canQuote": {
            "automaticApproval": ["as:Public"],
            "manualApproval": ["https://ex/f"],
        } } });
        assert_eq!(parser(&json, &options).quote_policy(), (2 << 16) | 4);

        let json = json!({ "interactionPolicy": { "canQuote": {
            "automaticApproval": ["https://ex/a"],
        } } });
        assert_eq!(parser(&json, &options).quote_policy(), 0);

        let json = json!({ "interactionPolicy": { "canQuote": {
            "automaticApproval": ["as:Public", "https://ex/f", "https://ex/g", "https://ex/a", "https://other/x"],
        } } });
        assert_eq!(parser(&json, &options).quote_policy(), 15 << 16);
    }

    #[test]
    fn only_the_first_public_spelling_is_deleted_so_a_second_is_unsupported() {
        let options = opts();
        let json = json!({ "interactionPolicy": { "canQuote": {
            "automaticApproval": ["as:Public", "Public", "https://www.w3.org/ns/activitystreams#Public"],
        } } });
        assert_eq!(parser(&json, &options).quote_policy(), 3 << 16);
    }

    #[test]
    fn a_malformed_policy_is_zero_or_unsupported_never_a_crash() {
        let options = opts();
        let hash_sub = json!({ "interactionPolicy": { "canQuote": {
            "automaticApproval": { "a": 1 },
        } } });
        assert_eq!(parser(&hash_sub, &options).quote_policy(), 1 << 16);

        for canquote in [json!(["x"]), json!(5), json!("automaticApprovalX")] {
            let json = json!({ "interactionPolicy": { "canQuote": canquote } });
            assert_eq!(parser(&json, &options).quote_policy(), 0);
        }
        assert_eq!(
            parser(&json!({ "interactionPolicy": "x" }), &options).quote_policy(),
            0
        );
        assert_eq!(parser(&json!({}), &options).quote_policy(), 0);
    }

    #[test]
    fn quote_keys_are_scanned_in_order() {
        let options = opts();
        let json = json!({ "quoteUrl": "https://x/3", "quoteUri": "https://x/4", "_misskey_quote": "https://x/2" });
        assert_eq!(
            parser(&json, &options).quote_uri(),
            Some(json!("https://x/2"))
        );

        let json = json!({ "quote": "", "_misskey_quote": "https://x/2" });
        assert_eq!(parser(&json, &options).quote_uri(), Some(json!("")));

        let json = json!({ "quote": [null, "https://x/5"] });
        assert_eq!(parser(&json, &options).quote_uri(), None);

        let json = json!({ "quote": [], "_misskey_quote": "https://x/2" });
        assert_eq!(
            parser(&json, &options).quote_uri(),
            Some(json!("https://x/2"))
        );

        assert_eq!(parser(&json!({ "quote": 5 }), &options).quote_uri(), None);
    }

    #[test]
    fn a_string_object_carries_no_quote() {
        let options = opts();
        let json = json!({ "object": "a quote here" });
        let p = parser(&json, &options);
        assert!(!p.is_quote());
        assert_eq!(p.quoted_object(), None);
        assert!(!p.legacy_quote());
        assert_eq!(p.quote_policy(), 0);
    }

    #[test]
    fn legacy_quote_is_key_presence_not_value_presence() {
        let options = opts();
        assert!(parser(&json!({ "quoteUrl": "x" }), &options).legacy_quote());
        assert!(!parser(&json!({ "quote": null }), &options).legacy_quote());
        assert!(!parser(&json!({ "quote": "x" }), &options).legacy_quote());
    }

    #[test]
    fn processed_text_returns_the_raw_text_for_a_note() {
        let options = opts();
        let ctx = NoContext;
        assert_eq!(
            parser(&json!({ "type": "Note", "content": "c" }), &options).processed_text(&ctx),
            json!("c")
        );
        assert_eq!(
            parser(&json!({ "type": "Note", "content": 5 }), &options).processed_text(&ctx),
            json!(5)
        );
        assert_eq!(
            parser(&json!({ "type": "Note" }), &options).processed_text(&ctx),
            json!("")
        );
    }

    #[test]
    fn processed_text_builds_the_converted_document_without_escaping_the_parts() {
        let options = opts();
        let ctx = NoContext;
        let json =
            json!({ "type": "Video", "name": "T", "summary": "S", "id": "https://example.com/1" });
        let text = parser(&json, &options).processed_text(&ctx);
        let text = text.as_str().unwrap();
        assert!(text.starts_with("<h2>T</h2>\n\nS\n\n<p><a href=\"https://example.com/1\""));

        let json = json!({ "type": "Video", "name": "a & b", "summary": "<i>s</i>", "id": "z" });
        assert_eq!(
            parser(&json, &options).processed_text(&ctx),
            json!("<h2>a & b</h2>\n\n<i>s</i>\n\n<p>z</p>")
        );

        assert_eq!(
            parser(&json!({ "type": "Video", "name": "T" }), &options).processed_text(&ctx),
            json!("<h2>T</h2>\n\n")
        );
    }

    #[test]
    fn processed_spoiler_text_is_empty_for_a_converted_type() {
        let options = opts();
        assert_eq!(
            parser(&json!({ "type": "Video", "summary": "S" }), &options).processed_spoiler_text(),
            json!("")
        );
        assert_eq!(
            parser(&json!({ "type": "Note", "summary": "S" }), &options).processed_spoiler_text(),
            json!("S")
        );
    }

    #[test]
    fn counts_are_guarded_on_both_hashes() {
        let options = opts();
        assert_eq!(
            parser(&json!({ "likes": { "totalItems": 3 } }), &options).favourites_count(),
            Some(&json!(3))
        );
        assert_eq!(
            parser(&json!({ "likes": 3 }), &options).favourites_count(),
            None
        );
        assert_eq!(
            parser(&json!({ "shares": { "totalItems": "x" } }), &options).reblogs_count(),
            Some(&json!("x"))
        );
    }

    #[test]
    fn reply_is_presence_of_in_reply_to() {
        let options = opts();
        assert!(parser(&json!({ "inReplyTo": 0 }), &options).reply());
        assert!(!parser(&json!({ "inReplyTo": [] }), &options).reply());
        assert!(!parser(&json!({ "inReplyTo": false }), &options).reply());
        assert!(!parser(&json!({ "inReplyTo": "" }), &options).reply());
    }

    #[test]
    fn the_normalized_locale_table_is_built_from_the_generated_one() {
        assert_eq!(normalized_locale_name("en"), Some("en"));
        assert_eq!(normalized_locale_name("zh-cn"), Some("zh-CN"));
        assert_eq!(normalized_locale_name("pt-br"), None);
        assert_eq!(normalized_locale_name("zz"), None);
    }
}
