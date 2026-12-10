use crate::config::routes::Routes;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OStatusTagManager {
    local_domain: String,
}

impl OStatusTagManager {
    pub fn new(local_domain: impl Into<String>) -> Self {
        Self {
            local_domain: local_domain.into(),
        }
    }

    pub fn unique_tag(&self, date: &str, id: i64, object_type: &str) -> String {
        format!(
            "tag:{},{date}:objectId={id}:objectType={object_type}",
            self.local_domain
        )
    }

    pub fn is_local_id(&self, id: &str) -> bool {
        id.starts_with(&format!("tag:{}", self.local_domain))
    }

    pub fn unique_tag_to_local_id(&self, tag: &str, expected_type: &str) -> Option<String> {
        if !self.is_local_id(tag) {
            return None;
        }
        let needle = "objectId=";
        let tail = format!(":objectType={expected_type}");
        let mut search = tag;
        let mut consumed = 0usize;
        while let Some(offset) = search[consumed..].find(needle) {
            let start = consumed + offset + needle.len();
            let digits: String = tag[start..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if !digits.is_empty() && tag[start + digits.len()..].starts_with(&tail) {
                return Some(digits);
            }
            consumed = consumed + offset + needle.len();
            search = tag;
        }
        None
    }

    pub fn uri_for(&self, routes: &Routes, target: &Target<'_>) -> Option<String> {
        if !target.local() {
            return target.uri().map(str::to_owned);
        }

        match target {
            Target::Person { username, .. } => Some(routes.account_url(username)),
            Target::Status {
                uri,
                id,
                created_at,
                ..
            } => Some(
                uri.map(str::to_owned)
                    .unwrap_or_else(|| self.unique_tag(created_at, *id, "Status")),
            ),
            Target::Other { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target<'a> {
    Person {
        local: bool,
        uri: Option<&'a str>,
        username: &'a str,
    },
    Status {
        local: bool,
        uri: Option<&'a str>,
        id: i64,
        created_at: &'a str,
    },
    Other {
        local: bool,
        uri: Option<&'a str>,
    },
}

impl Target<'_> {
    fn local(&self) -> bool {
        match self {
            Target::Person { local, .. }
            | Target::Status { local, .. }
            | Target::Other { local, .. } => *local,
        }
    }

    fn uri(&self) -> Option<&str> {
        match self {
            Target::Person { uri, .. } | Target::Status { uri, .. } | Target::Other { uri, .. } => {
                *uri
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager() -> OStatusTagManager {
        OStatusTagManager::new("example.com")
    }

    #[test]
    fn a_tag_round_trips() {
        let tag = manager().unique_tag("2016-03-15", 1234, "Status");
        assert_eq!(
            tag,
            "tag:example.com,2016-03-15:objectId=1234:objectType=Status"
        );
        assert_eq!(
            manager().unique_tag_to_local_id(&tag, "Status").as_deref(),
            Some("1234")
        );
    }

    #[test]
    fn the_expected_type_must_match_exactly() {
        let tag = manager().unique_tag("2016-03-15", 1234, "Status");
        assert_eq!(manager().unique_tag_to_local_id(&tag, "Account"), None);
        assert_eq!(manager().unique_tag_to_local_id(&tag, "status"), None);
    }

    #[test]
    fn a_foreign_tag_is_not_local() {
        let manager = manager();
        assert!(!manager.is_local_id("tag:other.example,2016-03-15:objectId=1:objectType=Status"));
        assert_eq!(
            manager.unique_tag_to_local_id(
                "tag:other.example,2016-03-15:objectId=1:objectType=Status",
                "Status"
            ),
            None
        );
    }

    #[test]
    fn the_locality_test_is_a_bare_prefix() {
        assert!(
            manager().is_local_id("tag:example.com.evil,2016-03-15:objectId=1:objectType=Status")
        );
        assert!(manager().is_local_id("tag:example.commercial"));
        assert!(!manager().is_local_id("tag:sub.example.com"));
    }

    #[test]
    fn a_malformed_id_does_not_match() {
        let manager = manager();
        for tag in [
            "tag:example.com,2016-03-15:objectId=:objectType=Status",
            "tag:example.com,2016-03-15:objectId=-1:objectType=Status",
            "tag:example.com,2016-03-15:objectId=12 :objectType=Status",
            "tag:example.com,2016-03-15:objectId=12:objectTypeStatus",
            "tag:example.com",
        ] {
            assert_eq!(manager.unique_tag_to_local_id(tag, "Status"), None, "{tag}");
        }
    }

    #[test]
    fn the_pattern_is_unanchored() {
        assert_eq!(
            manager()
                .unique_tag_to_local_id(
                    "tag:example.com,x:junk:objectId=99:objectType=Status:more",
                    "Status"
                )
                .as_deref(),
            Some("99")
        );
    }

    #[test]
    fn uri_for_matches_rails() {
        let manager = OStatusTagManager::new("cb6e6126.ngrok.io");
        let routes = Routes::new("cb6e6126.ngrok.io", true);

        assert_eq!(
            manager.uri_for(
                &routes,
                &Target::Person {
                    local: true,
                    uri: None,
                    username: "alice",
                }
            ),
            Some("https://cb6e6126.ngrok.io/users/alice".to_owned())
        );
        assert_eq!(
            manager.uri_for(
                &routes,
                &Target::Person {
                    local: false,
                    uri: Some("https://r.example/u/bob"),
                    username: "bob",
                }
            ),
            Some("https://r.example/u/bob".to_owned())
        );
        assert_eq!(
            manager.uri_for(
                &routes,
                &Target::Status {
                    local: true,
                    uri: Some("https://cb/x"),
                    id: 5,
                    created_at: "2020-01-02",
                }
            ),
            Some("https://cb/x".to_owned())
        );
        assert_eq!(
            manager.uri_for(
                &routes,
                &Target::Status {
                    local: true,
                    uri: None,
                    id: 5,
                    created_at: "2020-01-02",
                }
            ),
            Some("tag:cb6e6126.ngrok.io,2020-01-02:objectId=5:objectType=Status".to_owned())
        );
        assert_eq!(
            manager.uri_for(
                &routes,
                &Target::Other {
                    local: true,
                    uri: Some("https://cb6e6126.ngrok.io/contexts/1-2"),
                }
            ),
            None
        );
    }
}
