//! `SEO::ProfilePageSerializer`: an account's profile page, its account the main entity.

use serde_json::{json, Value};

use super::person_serializer::{self, Person};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilePage {
    /// `object.created_at.iso8601`.
    pub date_published: String,
    /// `object.updated_at.iso8601`.
    pub date_modified: String,
    pub main_entity: Person,
}

pub fn serializable_hash(page: &ProfilePage) -> Value {
    json!({
        "context": "https://schema.org",
        "type": "ProfilePage",
        "date_published": page.date_published,
        "date_modified": page.date_modified,
        "main_entity": person_serializer::serializable_hash(&page.main_entity),
    })
}
