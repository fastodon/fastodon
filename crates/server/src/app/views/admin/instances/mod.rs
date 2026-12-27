pub mod dashboard;
pub mod index;
pub mod instance;
pub mod show;

pub use crate::models::record_filters::instance::KEYS as FILTER_KEYS;

pub const FAILURE_THRESHOLD_DAYS: i64 = 7;

pub const AVAILABILITY_DAYS: i64 = 14;

pub const LOGS_LIMIT: i64 = 5;
