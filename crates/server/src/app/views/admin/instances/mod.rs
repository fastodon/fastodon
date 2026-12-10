pub mod dashboard;
pub mod index;
pub mod instance;
pub mod show;

pub const FILTER_KEYS: [&str; 3] = ["limited", "by_domain", "availability"];

pub const FAILURE_THRESHOLD_DAYS: i64 = 7;

pub const AVAILABILITY_DAYS: i64 = 14;

pub const LOGS_LIMIT: i64 = 5;
