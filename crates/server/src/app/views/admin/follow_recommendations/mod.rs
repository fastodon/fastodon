pub mod account;
pub mod show;

pub const BATCH_OBJECT_NAME: &str = "form_account_batch";

pub const RELATIONSHIP_FILTER_KEYS: [&str; 6] = [
    "relationship",
    "status",
    "by_domain",
    "activity",
    "order",
    "location",
];
