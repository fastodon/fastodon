use crate::app::serializers::ap_serializer::Doc;

#[derive(Debug, Clone)]
pub struct FilterResult {
    pub filter: Doc,
    pub keyword_matches: Option<Vec<String>>,
    pub status_matches: Option<Vec<String>>,
}

impl FilterResult {
    pub fn from_match(filter: Doc, keyword_matches: &[String], status_matches: &[i64]) -> Self {
        Self {
            filter,
            keyword_matches: (!keyword_matches.is_empty()).then(|| keyword_matches.to_vec()),
            status_matches: (!status_matches.is_empty())
                .then(|| status_matches.iter().map(ToString::to_string).collect()),
        }
    }
}
