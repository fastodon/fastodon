pub mod index;
pub mod show;
pub mod tag;

pub const OBJECT_NAME: &str = "tag";

pub const DOM_CLASS: &str = "tag";

pub const MODERATION_STATUSES: [&str; 7] = [
    "reviewed",
    "review_requested",
    "unreviewed",
    "trendable",
    "not_trendable",
    "usable",
    "not_usable",
];
