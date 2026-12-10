use serde_json::{json, Value};
pub static ACRONYMS: &[(&str, &str)] = &[
    ("activitypub", "ActivityPub"),
    ("activitystreams", "ActivityStreams"),
    ("ascii", "ASCII"),
    ("cli", "CLI"),
    ("deepl", "DeepL"),
    ("dsl", "DSL"),
    ("jsonld", "JsonLd"),
    ("oauth", "OAuth"),
    ("oembed", "OEmbed"),
    ("ostatus", "OStatus"),
    ("pubsubhubbub", "PubSubHubbub"),
    ("rest", "REST"),
    ("rss", "RSS"),
    ("statsd", "StatsD"),
    ("seo", "SEO"),
    ("toc", "TOC"),
    ("url", "URL"),
    ("opentelemetry", "OpenTelemetry"),
];
pub static EXTENSION_NAMES: &[&str] = &[
    "manually_approves_followers",
    "sensitive",
    "hashtag",
    "moved_to",
    "also_known_as",
    "emoji",
    "featured",
    "property_value",
    "atom_uri",
    "conversation",
    "focal_point",
    "blurhash",
    "discoverable",
    "indexable",
    "memorial",
    "voters_count",
    "suspended",
    "attribution_domains",
    "profile_settings",
    "quote_requests",
    "quotes",
    "interaction_policies",
    "quote_authorizations",
    "feature_requests",
    "featured_collections",
    "feature_authorizations",
    "actor_featured_collections",
];
pub fn extension_value(name: &str) -> Option<Value> {
    match name {
        "manually_approves_followers" => {
            Some(json!({"manuallyApprovesFollowers":"as:manuallyApprovesFollowers"}))
        }
        "sensitive" => Some(json!({"sensitive":"as:sensitive"})),
        "hashtag" => Some(json!({"Hashtag":"as:Hashtag"})),
        "moved_to" => Some(json!({"movedTo":{"@id":"as:movedTo","@type":"@id"}})),
        "also_known_as" => Some(json!({"alsoKnownAs":{"@id":"as:alsoKnownAs","@type":"@id"}})),
        "emoji" => Some(json!({"toot":"http://joinmastodon.org/ns#","Emoji":"toot:Emoji"})),
        "featured" => Some(
            json!({"toot":"http://joinmastodon.org/ns#","featured":{"@id":"toot:featured","@type":"@id"},"featuredTags":{"@id":"toot:featuredTags","@type":"@id"}}),
        ),
        "property_value" => Some(
            json!({"schema":"http://schema.org#","PropertyValue":"schema:PropertyValue","value":"schema:value"}),
        ),
        "atom_uri" => Some(json!({"ostatus":"http://ostatus.org#","atomUri":"ostatus:atomUri"})),
        "conversation" => Some(
            json!({"ostatus":"http://ostatus.org#","inReplyToAtomUri":"ostatus:inReplyToAtomUri","conversation":"ostatus:conversation"}),
        ),
        "focal_point" => Some(
            json!({"toot":"http://joinmastodon.org/ns#","focalPoint":{"@container":"@list","@id":"toot:focalPoint"}}),
        ),
        "blurhash" => {
            Some(json!({"toot":"http://joinmastodon.org/ns#","blurhash":"toot:blurhash"}))
        }
        "discoverable" => {
            Some(json!({"toot":"http://joinmastodon.org/ns#","discoverable":"toot:discoverable"}))
        }
        "indexable" => {
            Some(json!({"toot":"http://joinmastodon.org/ns#","indexable":"toot:indexable"}))
        }
        "memorial" => {
            Some(json!({"toot":"http://joinmastodon.org/ns#","memorial":"toot:memorial"}))
        }
        "voters_count" => {
            Some(json!({"toot":"http://joinmastodon.org/ns#","votersCount":"toot:votersCount"}))
        }
        "suspended" => {
            Some(json!({"toot":"http://joinmastodon.org/ns#","suspended":"toot:suspended"}))
        }
        "attribution_domains" => Some(
            json!({"toot":"http://joinmastodon.org/ns#","attributionDomains":{"@id":"toot:attributionDomains","@container":"@set"}}),
        ),
        "profile_settings" => Some(
            json!({"toot":"http://joinmastodon.org/ns#","showFeatured":"toot:showFeatured","showMedia":"toot:showMedia","showRepliesInMedia":"toot:showRepliesInMedia"}),
        ),
        "quote_requests" => Some(json!({"QuoteRequest":"https://w3id.org/fep/044f#QuoteRequest"})),
        "quotes" => Some(
            json!({"quote":{"@id":"https://w3id.org/fep/044f#quote","@type":"@id"},"quoteUri":"http://fedibird.com/ns#quoteUri","_misskey_quote":"https://misskey-hub.net/ns#_misskey_quote","quoteAuthorization":{"@id":"https://w3id.org/fep/044f#quoteAuthorization","@type":"@id"}}),
        ),
        "interaction_policies" => Some(
            json!({"gts":"https://gotosocial.org/ns#","interactionPolicy":{"@id":"gts:interactionPolicy","@type":"@id"},"canFeature":{"@id":"https://w3id.org/fep/7aa9#canFeature","@type":"@id"},"canQuote":{"@id":"gts:canQuote","@type":"@id"},"automaticApproval":{"@id":"gts:automaticApproval","@type":"@id"},"manualApproval":{"@id":"gts:manualApproval","@type":"@id"}}),
        ),
        "quote_authorizations" => Some(
            json!({"gts":"https://gotosocial.org/ns#","QuoteAuthorization":"https://w3id.org/fep/044f#QuoteAuthorization","interactingObject":{"@id":"gts:interactingObject","@type":"@id"},"interactionTarget":{"@id":"gts:interactionTarget","@type":"@id"}}),
        ),
        "feature_requests" => {
            Some(json!({"FeatureRequest":"https://w3id.org/fep/7aa9#FeatureRequest"}))
        }
        "featured_collections" => Some(
            json!({"FeaturedCollection":"https://w3id.org/fep/7aa9#FeaturedCollection","FeaturedItem":"https://w3id.org/fep/7aa9#FeaturedItem","FeatureRequest":"https://w3id.org/fep/7aa9#FeatureRequest","FeatureAuthorization":"https://w3id.org/fep/7aa9#FeatureAuthorization","topic":{"@id":"https://w3id.org/fep/7aa9#topic","@type":"@id"},"featuredObject":{"@id":"https://w3id.org/fep/7aa9#featuredObject","@type":"@id"},"featureAuthorization":{"@id":"https://w3id.org/fep/7aa9#featureAuthorization","@type":"@id"}}),
        ),
        "feature_authorizations" => Some(
            json!({"gts":"https://gotosocial.org/ns#","FeatureAuthorization":"https://w3id.org/fep/7aa9#FeatureAuthorization","interactingObject":{"@id":"gts:interactingObject","@type":"@id"},"interactionTarget":{"@id":"gts:interactionTarget","@type":"@id"}}),
        ),
        "actor_featured_collections" => Some(
            json!({"featuredCollections":{"@id":"https://w3id.org/fep/7aa9#featuredCollections","@type":"@id"}}),
        ),
        _ => None,
    }
}
