pub mod compact;
pub mod context;
pub mod error;
pub mod expand;
pub mod flatten;
pub mod preloaded;
pub mod to_rdf;
pub mod utils;

pub use error::JsonLdError;

use std::collections::BTreeSet;
use std::sync::LazyLock;

pub static KEYWORDS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    [
        "@annotation",
        "@base",
        "@container",
        "@context",
        "@default",
        "@direction",
        "@embed",
        "@explicit",
        "@first",
        "@graph",
        "@id",
        "@import",
        "@included",
        "@index",
        "@json",
        "@language",
        "@list",
        "@nest",
        "@none",
        "@omitDefault",
        "@propagate",
        "@protected",
        "@preserve",
        "@requireAll",
        "@reverse",
        "@set",
        "@type",
        "@value",
        "@version",
        "@vocab",
    ]
    .into_iter()
    .collect()
});

pub const MAX_CONTEXTS_LOADED: usize = 50;

pub const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema#";

pub fn is_keyword(value: &str) -> bool {
    KEYWORDS.contains(value)
}

pub fn looks_like_keyword(value: &str) -> bool {
    let Some(rest) = value.strip_prefix('@') else {
        return false;
    };
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphabetic())
}
