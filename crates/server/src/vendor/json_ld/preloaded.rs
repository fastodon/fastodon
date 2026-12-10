use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

use super::context::{context_from_term_definitions, Context, Mapping, Options, TermDefinition};

/// `preloaded_data.json`, deflated by build.rs. It is read once, into `TABLE`, so the binary
/// carries 98 KB in place of 721 KB.
const PRELOADED_DEFLATED: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/preloaded_data.json.deflate"));

#[derive(Debug, Deserialize)]
struct RawMapping {
    #[serde(default)]
    null: bool,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTerm {
    term: String,
    id: Option<String>,
    index: Option<String>,
    type_mapping: Option<String>,
    // The generator omits the defaulted values to keep the embedded file small.
    #[serde(default)]
    container_mapping: Vec<String>,
    #[serde(default)]
    as_set: bool,
    language_mapping: Option<RawMapping>,
    direction_mapping: Option<RawMapping>,
    #[serde(default)]
    reverse_property: bool,
    nest: Option<String>,
    protected: Option<bool>,
    #[serde(default)]
    simple: bool,
    prefix: Option<bool>,
    context: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct RawContext {
    context_base: String,
    vocab: Option<String>,
    language: Option<String>,
    direction: Option<String>,
    processing_mode: Option<String>,
    terms: Vec<RawTerm>,
}

static TABLE: LazyLock<HashMap<String, RawContext>> = LazyLock::new(|| {
    let mut json = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::DeflateDecoder::new(PRELOADED_DEFLATED),
        &mut json,
    )
    .expect("preloaded_data.json inflates");
    serde_json::from_slice(&json).expect("preloaded_data.json parses")
});

fn to_mapping(raw: &Option<RawMapping>) -> Option<Mapping> {
    match raw {
        None => None,
        Some(raw) if raw.null => Some(Mapping::Null),
        Some(raw) => Some(Mapping::Value(raw.value.clone().unwrap_or_default())),
    }
}

pub fn lookup(canonical_url: &str, options: &Options) -> Option<Context> {
    let raw = TABLE.get(canonical_url)?;

    let definitions = raw
        .terms
        .iter()
        .map(|term| {
            let mut definition = TermDefinition {
                term: term.term.clone(),
                id: term.id.clone(),
                index: term.index.clone(),
                type_mapping: term.type_mapping.clone(),
                container_mapping: term.container_mapping.clone(),
                as_set: term.as_set,
                language_mapping: to_mapping(&term.language_mapping),
                direction_mapping: to_mapping(&term.direction_mapping),
                reverse_property: term.reverse_property,
                nest: term.nest.clone(),
                protected: term.protected,
                simple: term.simple,
                prefix: term.prefix,
                context: term.context.clone(),
            };
            definition.container_mapping.retain(|entry| entry != "@set");
            definition
        })
        .collect();

    let mut context = context_from_term_definitions(
        options,
        &raw.context_base,
        raw.vocab.as_deref(),
        raw.language.as_deref(),
        raw.processing_mode.as_deref(),
        definitions,
    );
    context.default_direction = raw.direction.clone();
    Some(context)
}

pub fn contains(canonical_url: &str) -> bool {
    TABLE.contains_key(canonical_url)
}

pub fn keys() -> Vec<&'static str> {
    let mut keys: Vec<&'static str> = TABLE.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contexts_mastodon_depends_on_are_preloaded() {
        for url in [
            "http://www.w3.org/ns/activitystreams",
            "http://w3id.org/security/v1",
            "http://w3id.org/identity/v1",
            "http://purl.archive.org/socialweb/webfinger",
        ] {
            assert!(contains(url), "{url} is not preloaded");
        }
    }

    #[test]
    fn activitystreams_carries_its_blank_node_vocab() {
        let context =
            lookup("http://www.w3.org/ns/activitystreams", &Options::default()).expect("preloaded");
        assert_eq!(context.vocab.as_deref(), Some("_:"));
        assert_eq!(
            context
                .term_definitions
                .get("Create")
                .and_then(|td| td.id.as_deref()),
            Some("https://www.w3.org/ns/activitystreams#Create")
        );
    }
}
