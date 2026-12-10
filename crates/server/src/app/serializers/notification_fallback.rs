use crate::vendor::i18n::interpolate;

use serde_json::Value;

use crate::config::Routes;
use crate::error::{AppError, AppResult};
use crate::vendor::action_view::{self, Content};

pub use crate::vendor::i18n::Translations;

#[derive(Debug, Clone, Default)]
pub struct NotificationFallback {
    pub kind: String,
    pub supported_notification_types: Option<Vec<String>>,
    pub event_present: bool,
    pub report_present: bool,
    pub collection_present: bool,
    pub account_mention: String,
    pub account_remote_domain: Option<String>,
    pub target_account_mention: String,
    pub event_target_name: String,
    pub sample_accounts_count: usize,
    pub account_warning_id: Option<i64>,
}

impl NotificationFallback {
    pub fn needs_fallback(&self) -> bool {
        needs_fallback(
            &self.kind,
            self.supported_notification_types.as_deref(),
            self.event_present,
            self.report_present,
            self.collection_present,
        )
    }

    pub fn as_json(
        &self,
        translations: &Translations,
        routes: &Routes,
        local_domain: &str,
    ) -> AppResult<Value> {
        Ok(serde_json::json!({
            "title": self.title(translations),
            "summary": self.summary(translations, routes, local_domain)?,
            "description": Value::Null
        }))
    }

    fn title(&self, translations: &Translations) -> Option<String> {
        let replacements = match self.kind.as_str() {
            "severed_relationships" => vec![("name", self.event_target_name.as_str())],
            "moderation_warning" => Vec::new(),
            "admin.sign_up" if self.sample_accounts_count > 1 => {
                let count = self.sample_accounts_count - 1;
                let plural = if count == 1 { "one" } else { "other" };
                return Some(interpolate(
                    &text(
                        translations,
                        &["admin_sign_up", "title_and_others_html", plural],
                    ),
                    &[
                        ("name", self.account_mention.as_str()),
                        ("count", &count.to_string()),
                    ],
                ));
            }
            "admin.sign_up" => vec![("name", self.account_mention.as_str())],
            "admin.report" => vec![
                (
                    "name",
                    self.account_remote_domain
                        .as_deref()
                        .unwrap_or(&self.account_mention),
                ),
                ("target", self.target_account_mention.as_str()),
            ],
            "added_to_collection" | "collection_update" => {
                vec![("name", self.account_mention.as_str())]
            }
            _ => return None,
        };
        let key = match self.kind.as_str() {
            "severed_relationships" => &["severed_relationships", "title"][..],
            "moderation_warning" => &["moderation_warning", "title"][..],
            "admin.sign_up" => &["admin_sign_up", "title_html"][..],
            "admin.report" => &["admin_report", "title_html"][..],
            "added_to_collection" => &["added_to_collection", "title_html"][..],
            "collection_update" => &["collection_update", "title_html"][..],
            _ => return None,
        };
        Some(interpolate(&text(translations, key), &replacements))
    }

    fn summary(
        &self,
        translations: &Translations,
        routes: &Routes,
        local_domain: &str,
    ) -> AppResult<Option<String>> {
        let sign_in = text(translations, &["generic", "sign_in"]);
        let link = |url: &str| action_view::link_to(Some(&Content::text(&sign_in)), url, &[]);
        Ok(match self.kind.as_str() {
            "severed_relationships" => Some(interpolate(
                &text(translations, &["severed_relationships", "summary_html"]),
                &[
                    ("from", local_domain),
                    ("target", self.event_target_name.as_str()),
                    ("link", &link(&routes.severed_relationships_url())),
                ],
            )),
            "moderation_warning" => {
                let warning_id = self.account_warning_id.ok_or_else(|| {
                    AppError::Internal("missing notification account warning".to_owned())
                })?;
                Some(interpolate(
                    &text(translations, &["moderation_warning", "summary_html"]),
                    &[("link", &link(&routes.disputes_strike_url(warning_id)))],
                ))
            }
            "admin.sign_up" | "admin.report" | "added_to_collection" | "collection_update" => {
                Some(interpolate(
                    &text(translations, &["generic", "summary_html"]),
                    &[("link", &link(&routes.root_url()))],
                ))
            }
            _ => None,
        })
    }
}

pub fn needs_fallback(
    kind: &str,
    supported: Option<&[String]>,
    event_present: bool,
    report_present: bool,
    collection_present: bool,
) -> bool {
    let Some(supported) = supported else {
        return false;
    };
    if crate::app::serializers::rest_serializer::notification_baseline(kind).unwrap_or(false)
        || supported.iter().any(|name| name == kind)
    {
        return false;
    }
    match kind {
        "severed_relationships" => event_present,
        "admin.report" => report_present,
        "added_to_collection" | "collection_update" => collection_present,
        _ => true,
    }
}

fn text(translations: &Translations, path: &[&str]) -> String {
    translations.text(&[&["notification_fallbacks"], path].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_fallbacks_follow_the_ruby_branches() {
        let rails_root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
        let routes = Routes::new("example.com", true);
        let english = Translations::load(rails_root, "en").unwrap();
        let severed = NotificationFallback {
            kind: "severed_relationships".to_owned(),
            supported_notification_types: Some(Vec::new()),
            event_present: true,
            event_target_name: "remote.example".to_owned(),
            ..Default::default()
        };
        assert!(severed.needs_fallback());
        let value = severed.as_json(&english, &routes, "example.com").unwrap();
        assert_eq!(value["title"], "Lost connections with remote.example");
        assert!(value["summary"]
            .as_str()
            .unwrap()
            .contains("https://example.com/severed_relationships"));

        let signup = NotificationFallback {
            kind: "admin.sign_up".to_owned(),
            account_mention: "<span>Alice</span>".to_owned(),
            sample_accounts_count: 2,
            ..Default::default()
        };
        assert_eq!(
            signup.title(&english).unwrap(),
            "<span>Alice</span> and one other signed up"
        );

        let collection = NotificationFallback {
            kind: "collection_update".to_owned(),
            account_mention: "<span>Alice</span>".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            collection.title(&english).unwrap(),
            "<span>Alice</span> updated a collection you are in"
        );

        let german = Translations::load(rails_root, "de").unwrap();
        assert!(collection
            .title(&german)
            .unwrap()
            .contains("aktualisierte eine Sammlung"));
    }
}
