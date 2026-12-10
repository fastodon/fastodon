use crate::vendor::ruby_string::is_nil_or_blank;
use serde_json::Value;

use crate::app::serializers::ap_serializer::Node;

#[derive(Debug, Clone, Default)]
pub struct Collection {
    pub id: Option<String>,
    pub ordered: bool,
    pub size: Option<i64>,
    pub items: Option<Vec<Node>>,
    pub page: Option<Value>,
    pub part_of: Option<String>,
    pub first: Option<Node>,
    pub last: Option<Node>,
    pub next: Option<String>,
    pub prev: Option<String>,
}

pub const MODEL_NAME: &str = "activitypub::collectionpresenter";

pub const UPDATED_AT: &str = "19700101000000000000000";

pub fn cache_key(id: Option<&str>) -> String {
    format!("{MODEL_NAME}/{}-{UPDATED_AT}", id.unwrap_or(MODEL_NAME))
}

impl Collection {
    pub(crate) fn is_page(&self) -> bool {
        !is_nil_or_blank(self.part_of.as_deref())
            || self
                .page
                .as_ref()
                .is_some_and(crate::app::helpers::json_ld_helper::present)
    }

    pub(crate) fn type_name(&self) -> &'static str {
        match (self.is_page(), self.ordered) {
            (true, true) => "OrderedCollectionPage",
            (true, false) => "CollectionPage",
            (false, true) => "OrderedCollection",
            (false, false) => "Collection",
        }
    }
}
