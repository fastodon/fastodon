pub mod confirm_suspension;
pub mod edit;
pub mod form;
pub mod new;

pub const OBJECT_NAME: &str = "domain_block";

pub const DOM_CLASS: &str = "domain_block";

pub const SEVERITIES: [&str; 3] = ["silence", "suspend", "noop"];

pub const HIDDEN_KEYS: [&str; 7] = [
    "domain",
    "severity",
    "reject_media",
    "reject_reports",
    "obfuscate",
    "private_comment",
    "public_comment",
];
