pub mod account_actions_helper;
pub mod account_moderation_notes_helper;
pub mod accounts_helper;
pub mod action_logs_helper;
pub mod announcements_helper;
pub mod content_policies_helper;
pub mod dashboard_helper;
pub mod disputes_helper;
pub mod filter_helper;
pub mod ip_blocks_helper;
pub mod moderation_subscriptions_helper;
pub mod moderation_suggestions_helper;
pub mod roles_helper;
pub mod server_checks_helper;
pub mod settings;
pub mod settings_helper;
pub mod tags_helper;
pub mod trends;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::{TimeZone, Utc};

    use super::{
        account_actions_helper, announcements_helper, content_policies_helper, ip_blocks_helper,
        roles_helper, tags_helper,
    };
    use crate::app::helpers::filters_helper::Translation;

    fn text(value: &str) -> Translation<'_> {
        Translation {
            text: value,
            html_safe: false,
        }
    }

    #[test]
    fn compact_admin_helpers_follow_the_rails_shapes() {
        let expected_label = "Moderate<span class=\"hint\">Limit reach</span>";
        assert_eq!(
            account_actions_helper::account_action_type_label(
                text("Moderate"),
                text("Limit reach")
            ),
            expected_label
        );
        assert_eq!(
            ip_blocks_helper::ip_blocks_severity_label(text("Moderate"), text("Limit reach")),
            expected_label
        );
        assert_eq!(
            roles_helper::privilege_label(text("Moderate"), text("Limit reach")),
            expected_label
        );

        let now = Utc.with_ymd_and_hms(2026, 8, 2, 15, 7, 42).unwrap();
        assert_eq!(
            announcements_helper::datetime_pattern(),
            "[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}(:[0-9]{2}){1,2}"
        );
        assert_eq!(
            announcements_helper::datetime_placeholder(now),
            "2026-08-02T15:07"
        );

        let translated = content_policies_helper::policy_list(["silence", "suspend"], |key| {
            key.rsplit('.').next().unwrap().to_uppercase()
        });
        assert_eq!(translated, "SILENCE · SUSPEND");

        let options = tags_helper::admin_tags_moderation_options(|key| key.to_owned());
        assert_eq!(options.len(), 7);
        assert_eq!(
            options.first(),
            Some(&("admin.tags.moderation.reviewed".to_owned(), "reviewed"))
        );
        assert_eq!(
            options.last(),
            Some(&("admin.tags.moderation.not_usable".to_owned(), "not_usable"))
        );

        let flags = HashMap::from([("manage_users", 1), ("manage_roles", 2)]);
        assert_eq!(
            roles_helper::disable_permissions(&["manage_users", "manage_roles"], &flags, 1),
            vec!["manage_roles"]
        );
    }
}
