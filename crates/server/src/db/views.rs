pub const ACCOUNT_SUMMARIES_V01: &str = include_str!("views/account_summaries_v01.sql");
pub const ACCOUNT_SUMMARIES_V02: &str = include_str!("views/account_summaries_v02.sql");
pub const FOLLOW_RECOMMENDATIONS_V01: &str = include_str!("views/follow_recommendations_v01.sql");
pub const FOLLOW_RECOMMENDATIONS_V02: &str = include_str!("views/follow_recommendations_v02.sql");
pub const GLOBAL_FOLLOW_RECOMMENDATIONS_V01: &str =
    include_str!("views/global_follow_recommendations_v01.sql");
pub const INSTANCES_V01: &str = include_str!("views/instances_v01.sql");
pub const USER_IPS_V01: &str = include_str!("views/user_ips_v01.sql");

pub fn definition(name: &str, version: u32) -> Option<&'static str> {
    match (name, version) {
        ("account_summaries", 1) => Some(ACCOUNT_SUMMARIES_V01),
        ("account_summaries", 2) => Some(ACCOUNT_SUMMARIES_V02),
        ("follow_recommendations", 1) => Some(FOLLOW_RECOMMENDATIONS_V01),
        ("follow_recommendations", 2) => Some(FOLLOW_RECOMMENDATIONS_V02),
        ("global_follow_recommendations", 1) => Some(GLOBAL_FOLLOW_RECOMMENDATIONS_V01),
        ("instances", 1) => Some(INSTANCES_V01),
        ("user_ips", 1) => Some(USER_IPS_V01),
        _ => None,
    }
}
