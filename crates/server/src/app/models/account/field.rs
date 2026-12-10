use crate::vendor::addressable_uri::Uri;
use crate::vendor::html_parse;
use crate::vendor::ruby_string;
use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use scraper::Node;

pub const MAX_CHARACTERS_LOCAL: usize = 255;
pub const MAX_CHARACTERS_COMPAT: usize = 2_047;

pub const ACCEPTED_SCHEMES: [&str; 1] = ["https"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub local: bool,
    pub verified_at: Option<NaiveDateTime>,
}

impl Field {
    pub fn new(local: bool, raw_name: &str, raw_value: &str, verified: bool) -> Self {
        Self {
            name: sanitize(raw_name, local),
            value: sanitize(raw_value, local),
            local,
            verified_at: verified.then(|| chrono::DateTime::UNIX_EPOCH.naive_utc()),
        }
    }

    pub fn from_attributes(
        local: bool,
        raw_name: &str,
        raw_value: &str,
        verified_at: Option<&str>,
    ) -> Self {
        Self::try_from_attributes(local, raw_name, raw_value, verified_at)
            .unwrap_or_else(|| Self::new(local, raw_name, raw_value, false))
    }

    pub fn try_from_attributes(
        local: bool,
        raw_name: &str,
        raw_value: &str,
        verified_at: Option<&str>,
    ) -> Option<Self> {
        let parsed = match verified_at {
            Some(value) if !value.trim().is_empty() => Some(
                crate::vendor::ruby_datetime::parse_activitypub_datetime(value)?,
            ),
            _ => None,
        };
        Some(Self {
            name: sanitize(raw_name, local),
            value: sanitize(raw_value, local),
            local,
            verified_at: parsed,
        })
    }

    pub fn is_verified(&self) -> bool {
        self.verified_at.is_some()
    }

    pub fn character_limit(&self) -> usize {
        character_limit(self.local)
    }

    pub fn value_for_verification(&self) -> Option<String> {
        if self.local {
            Some(self.value.clone())
        } else {
            self.extract_url_from_html()
        }
    }

    pub fn is_verifiable(&self) -> bool {
        let Some(target) = self.value_for_verification() else {
            return false;
        };
        if is_blank(&target) {
            return false;
        }

        let Ok(parsed) = Uri::parse_str(&target) else {
            return false;
        };
        let normalized_host = parsed.normalized_host();

        ACCEPTED_SCHEMES.contains(&parsed.scheme().unwrap_or_default())
            && parsed.user().is_none()
            && parsed.password().is_none()
            && parsed.host().is_some_and(|host| !is_blank(host))
            && normalized_host.as_deref() == parsed.host()
            && (parsed.path().is_empty() || parsed.path() == parsed.normalized_path())
    }

    pub fn requires_verification(&self) -> bool {
        !self.is_verified() && self.is_verifiable()
    }

    pub fn mark_verified(&mut self, now: NaiveDateTime) {
        self.verified_at = Some(now);
    }

    pub fn mark_verified_in(
        &mut self,
        original: &mut serde_json::Map<String, serde_json::Value>,
        now: NaiveDateTime,
    ) {
        self.mark_verified(now);
        original.insert(
            "verified_at".to_owned(),
            serde_json::Value::String(now.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string()),
        );
    }

    pub fn to_h(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "value": self.value,
            "verified_at": self.verified_at.map(|value| {
                value.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string()
            }),
        })
    }

    pub fn extract_url_from_html(&self) -> Option<String> {
        let doc = html_parse::parse_fragment_checked(&self.value).ok()?;
        let wrapper = doc.tree.root().children().next()?;

        let mut children = wrapper.children();
        let first = children.next()?;
        if children.next().is_some() {
            return None;
        }

        let element = first.value().as_element()?;
        if element.name() != "a" {
            return None;
        }

        let text = text_content(first);
        let href = element.attr("href")?;
        (href == text).then(|| href.to_owned())
    }
}

pub fn character_limit(local: bool) -> usize {
    if local {
        MAX_CHARACTERS_LOCAL
    } else {
        MAX_CHARACTERS_COMPAT
    }
}

pub fn sanitize(str: &str, local: bool) -> String {
    ruby_string::strip(str)
        .chars()
        .take(character_limit(local))
        .collect()
}

fn text_content(node: ego_tree::NodeRef<'_, Node>) -> String {
    let mut out = String::new();
    for descendant in node.descendants() {
        if let Node::Text(text) = descendant.value() {
            out.push_str(text);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_value_is_verified_verbatim() {
        let field = Field::new(true, "Website", "https://example.com", false);
        assert_eq!(
            field.value_for_verification().as_deref(),
            Some("https://example.com")
        );
        assert!(field.is_verifiable());
        assert!(field.requires_verification());
    }

    #[test]
    fn an_uppercase_or_idn_host_is_not_yet_normalised_so_not_verifiable() {
        assert!(!Field::new(true, "x", "https://Example.com", false).is_verifiable());
    }

    #[test]
    fn userinfo_and_non_https_are_rejected() {
        assert!(!Field::new(true, "x", "https://user@example.com", false).is_verifiable());
        assert!(!Field::new(true, "x", "http://example.com", false).is_verifiable());
        assert!(!Field::new(true, "x", "HTTPS://example.com", false).is_verifiable());
    }

    #[test]
    fn blank_targets_are_not_verifiable() {
        assert!(!Field::new(true, "x", "", false).is_verifiable());
        assert!(!Field::new(true, "x", "   ", false).is_verifiable());
    }

    #[test]
    fn remote_extracts_the_single_anchor_whose_href_is_its_text() {
        let field = Field::new(
            false,
            "x",
            "<a href=\"https://example.com\">https://example.com</a>",
            false,
        );
        assert_eq!(
            field.value_for_verification().as_deref(),
            Some("https://example.com")
        );
        assert!(field.is_verifiable());
    }

    #[test]
    fn remote_anchor_with_mismatched_text_is_not_extracted() {
        let field = Field::new(
            false,
            "x",
            "<a href=\"https://example.com\">click here</a>",
            false,
        );
        assert_eq!(field.value_for_verification(), None);
        assert!(!field.is_verifiable());
    }

    #[test]
    fn already_verified_never_requires_verification() {
        let field = Field::new(true, "x", "https://example.com", true);
        assert!(field.is_verifiable());
        assert!(!field.requires_verification());
    }

    #[test]
    fn parses_and_marks_verified_at() {
        let mut field = Field::from_attributes(
            true,
            "site",
            "https://example.com",
            Some("2026-03-04T05:06:07+02:00"),
        );
        assert_eq!(
            field.verified_at.unwrap().to_string(),
            "2026-03-04 03:06:07"
        );
        let now = chrono::NaiveDate::from_ymd_opt(2026, 4, 5)
            .unwrap()
            .and_hms_opt(6, 7, 8)
            .unwrap();
        field.mark_verified(now);
        assert_eq!(field.verified_at, Some(now));
        assert_eq!(field.to_h()["name"], "site");
    }

    #[test]
    fn parser_limits_fail_closed() {
        let value = format!(
            "<a href=\"https://example.com\">{}https://example.com{}</a>",
            "<span>".repeat(400),
            "</span>".repeat(400)
        );
        assert_eq!(
            Field::new(false, "site", &value, false).extract_url_from_html(),
            None
        );
    }

    #[test]
    fn sanitize_strips_ascii_then_truncates_by_character() {
        let long = "é".repeat(3000);
        assert_eq!(
            sanitize(&format!("  {long}  "), false).chars().count(),
            2047
        );
        assert_eq!(sanitize(&long, true).chars().count(), 255);
    }
}
