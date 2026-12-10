use crate::app::lib::request::Environment;
use crate::app::lib::tag_manager::TagManager;
use crate::app::lib::webfinger::{self, Response};
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFollow {
    pub acct: Option<String>,
    pub addressable_template: Option<String>,
    pub errors: Vec<Error>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    AcctBlank,
    AcctInvalid,
    MissingResource,
}

pub const MODEL_NAME: &str = "remote_follow";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AcctBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "acct", "blank")
            }
            Self::AcctInvalid => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "acct", "invalid",
            ),
            Self::MissingResource => crate::app::lib::validation_error_formatter::Entry::key(
                MODEL_NAME,
                "acct",
                "remote_follow.missing_resource",
            ),
        }
    }
}

impl RemoteFollow {
    pub fn new(acct: Option<&str>, tag_manager: &TagManager) -> Self {
        Self {
            acct: normalize_acct(acct, tag_manager),
            addressable_template: None,
            errors: Vec::new(),
        }
    }

    pub fn validate(&self) -> Vec<Error> {
        let Some(acct) = self.acct.as_deref().filter(|acct| !is_blank(acct)) else {
            return vec![Error::AcctBlank];
        };
        if crate::validators::domain_validator::is_compliant_acct(acct) == Some(false) {
            vec![Error::AcctInvalid]
        } else {
            Vec::new()
        }
    }

    pub fn valid_with(
        &mut self,
        routes: &crate::config::Routes,
        fetch: impl FnOnce(&str) -> Result<Response, webfinger::FetchError>,
    ) -> bool {
        self.errors = self.validate();
        if !self.errors.is_empty() {
            return false;
        }
        let acct = self.acct.as_deref().unwrap_or_default();
        let domain = split_acct(acct).1;
        self.addressable_template = match domain {
            None => Some(format!(
                "{}?uri={{uri}}",
                routes.authorize_interaction_url()
            )),
            Some(_) => fetch(&format!("acct:{acct}")).ok().and_then(|response| {
                response
                    .link("http://ostatus.org/schema/1.0/subscribe", "template")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            }),
        };
        if self.addressable_template.is_none() {
            self.errors.push(Error::MissingResource);
        }
        self.errors.is_empty()
    }

    pub fn valid(&mut self, routes: &crate::config::Routes, environment: &Environment) -> bool {
        self.valid_with(routes, |uri| webfinger::fetch_blocking(uri, environment))
    }
}

fn split_acct(acct: &str) -> (&str, Option<&str>) {
    let fields = ruby_split_acct(acct);
    (
        fields.first().copied().unwrap_or_default(),
        fields.get(1).copied(),
    )
}

fn ruby_split_acct(acct: &str) -> Vec<&str> {
    let mut fields = acct.split('@').collect::<Vec<_>>();
    while fields.last() == Some(&"") {
        fields.pop();
    }
    fields
}

pub fn normalize_acct(value: Option<&str>, tag_manager: &TagManager) -> Option<String> {
    let value = value.filter(|value| !is_blank(value))?;
    let stripped = crate::vendor::ruby_string::strip(value);
    let stripped = stripped.strip_prefix('@').unwrap_or(stripped);
    let (username, domain) = split_acct(stripped);
    let domain = match domain {
        Some(domain) if !tag_manager.local_domain(Some(domain)) => {
            match crate::vendor::addressable_host::normalize_domain(Some(domain)) {
                Ok(domain) => domain,
                Err(_) => return Some(value.to_owned()),
            }
        }
        _ => None,
    };
    Some(match domain {
        Some(domain) => format!("{username}@{domain}"),
        None => username.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager() -> TagManager {
        TagManager::new("local.example", "web.example")
    }

    #[test]
    fn normalization_matches_remote_follow() {
        assert_eq!(
            normalize_acct(Some("  @alice@EXAMPLE.COM/  "), &manager()),
            Some("alice@example.com".to_owned())
        );
        assert_eq!(
            normalize_acct(Some("alice@LOCAL.EXAMPLE"), &manager()),
            Some("alice".to_owned())
        );
        assert_eq!(
            normalize_acct(Some("alice@"), &manager()),
            Some("alice".to_owned())
        );
        assert_eq!(
            normalize_acct(Some("alice@@remote.example"), &manager()),
            Some("alice@".to_owned())
        );
        assert_eq!(normalize_acct(None, &manager()), None);
    }

    #[test]
    fn local_and_remote_templates_follow_the_upstream_branches() {
        let routes = crate::config::Routes::new("web.example", true);
        let mut local = RemoteFollow::new(Some("alice@local.example"), &manager());
        assert!(local.valid_with(&routes, |_| unreachable!()));
        assert_eq!(
            local.addressable_template.as_deref(),
            Some("https://web.example/authorize_interaction?uri={uri}")
        );
        let mut remote = RemoteFollow::new(Some("alice@remote.example"), &manager());
        assert!(!remote.valid_with(&routes, |_| Err(webfinger::FetchError::Error("x".into()))));
        assert_eq!(remote.addressable_template, None);
        assert_eq!(remote.errors, vec![Error::MissingResource]);
        assert!(remote.valid_with(&routes, |_| {
            webfinger::Response::parse(
                r#"{"subject":"acct:alice@remote.example","links":[{"rel":"self","type":"application/activity+json","href":"https://remote.example/users/alice"},{"rel":"http://ostatus.org/schema/1.0/subscribe","template":"https://remote.example/follow?profile={uri}"}]}"#,
            )
            .map_err(|_| webfinger::FetchError::Error("parse".into()))
        }));
        assert_eq!(
            remote.addressable_template.as_deref(),
            Some("https://remote.example/follow?profile={uri}")
        );
    }
}
