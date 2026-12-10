//! `admin/accounts/moderation_actions`: the moderation action form of an account, and the report
//! action confirmation.

pub mod actions_text_box;
pub mod new;
pub mod preview;

pub const OBJECT_NAME: &str = "admin_account_action";

/// `Admin::AccountAction::TYPES + Admin::ModerationAction::TYPES`.
pub const COMBINED_TYPES: [&str; 7] = [
    "none",
    "disable",
    "sensitive",
    "silence",
    "suspend",
    "delete",
    "mark_as_sensitive",
];
