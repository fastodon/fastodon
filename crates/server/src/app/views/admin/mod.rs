pub mod account_warnings;
pub mod accounts;
pub mod action_logs;
pub mod announcements;
pub mod change_emails;
pub mod collections;
pub mod custom_emojis;
pub mod disputes;
pub mod domain_allows;
pub mod domain_blocks;
pub mod email_domain_blocks;
pub mod email_subscriptions;
pub mod export_domain_allows;
pub mod export_domain_blocks;
pub mod fasp;
pub mod follow_recommendations;
pub mod instances;
pub mod invites;
pub mod ip_blocks;
pub mod jobs;
pub mod moderation_subscriptions;
pub mod moderation_suggestions;
pub mod relationships;
pub mod relays;
pub mod report_notes;
pub mod reports;
pub mod roles;
pub mod rules;
pub mod server_checks;
pub mod settings;
pub mod shared;
pub mod software_updates;
pub mod status_edits;
pub mod statuses;
pub mod tags;
pub mod terms_of_service;
pub mod trends;
pub mod username_blocks;
pub mod users;
pub mod warning_presets;
pub mod webhooks;

use crate::vendor::action_view::{self, AttrValue, Content};

/// `options_for_select`'s `<option>`; the label is text unless given as [`Content::Safe`].
pub fn option(label: impl Into<Content>, value: &str, selected: bool) -> String {
    let mut attributes = Vec::new();
    if selected {
        attributes.push(("selected".to_owned(), AttrValue::str("selected")));
    }
    attributes.push(("value".to_owned(), AttrValue::str(value)));
    action_view::tag("option", Some(&label.into()), &attributes)
}

/// `select_tag(name, options)`.
pub fn select(name: &str, options: &[String]) -> String {
    action_view::tag(
        "select",
        Some(&Content::safe(options.join("\n"))),
        &[
            ("name".to_owned(), AttrValue::str(name)),
            ("id".to_owned(), AttrValue::str(name)),
        ],
    )
}
