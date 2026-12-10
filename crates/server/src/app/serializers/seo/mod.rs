//! `SEO::*Serializer`: the schema.org documents `StatusesHelper#render_seo_schema` embeds.
//! They produce snake_case keys; `SEO::Adapter` camelizes them.

pub mod person_serializer;
pub mod profile_page_serializer;
pub mod social_media_posting_serializer;

use serde_json::{json, Value};

/// An `InteractionCounter` of an `interaction_statistic` list.
fn interaction_counter(interaction_type: &str, count: i64) -> Value {
    json!({
        "type": "InteractionCounter",
        "interaction_type": interaction_type,
        "user_interaction_count": count,
    })
}
