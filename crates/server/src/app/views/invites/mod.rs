pub mod form;
pub mod index;
pub mod invite;

pub const OBJECT_NAME: &str = "invite";

pub const DOM_CLASS: &str = "invite";

pub const MAX_USES_COUNTS: [i64; 6] = [1, 5, 10, 25, 50, 100];

pub const EXPIRATION_DURATIONS: [i64; 6] = [1800, 3600, 21_600, 43_200, 86_400, 604_800];
