//! `admin/moderation_suggestions`. `confirm_downgrade` and `confirm_reject` are only rendered by
//! `apply`, which fails before it renders anything upstream, so they are not ported.

pub mod index;
pub mod moderation_suggestion_target;
pub mod moderation_suggestions;
