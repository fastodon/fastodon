pub const JSON_ALIASES: [&str; 5] = [
    "text/x-json",
    "application/jsonrequest",
    "application/jrd+json",
    "application/activity+json",
    "application/ld+json",
];

pub const XML_ALIASES: [&str; 3] = [
    "application/xml",
    "application/atom+xml",
    "application/xrd+xml",
];

pub fn symbol_for(content_type: &str) -> Option<&'static str> {
    let bare = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    if bare == "application/json" || JSON_ALIASES.contains(&bare.as_str()) {
        return Some("json");
    }
    if bare == "text/xml" || XML_ALIASES.contains(&bare.as_str()) {
        return Some("xml");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_alias_resolves_to_its_symbol() {
        assert_eq!(symbol_for("application/json"), Some("json"));
        assert_eq!(symbol_for("application/activity+json"), Some("json"));
        assert_eq!(symbol_for("application/ld+json"), Some("json"));
        assert_eq!(symbol_for("text/xml"), Some("xml"));
        assert_eq!(symbol_for("application/xrd+xml"), Some("xml"));
    }

    #[test]
    fn parameters_and_case_are_ignored() {
        assert_eq!(
            symbol_for("application/LD+JSON; profile=\"https://www.w3.org/ns/activitystreams\""),
            Some("json")
        );
    }

    #[test]
    fn an_unregistered_type_has_no_symbol() {
        assert_eq!(symbol_for("text/html"), None);
        assert_eq!(symbol_for(""), None);
    }
}
