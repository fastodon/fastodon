//! `FeatureUsageTracker`: per-day counts of which client feature (`ref`) led to an action.

use chrono::{DateTime, Utc};

/// `REF_VALUES`: any other reference counts as `unknown`.
pub const REF_VALUES: [&str; 10] = [
    "author_attribution",
    "collection",
    "featured_account",
    "hover_card",
    "inline_suggestions",
    "onboarding",
    "profile",
    "search",
    "status",
    "suggestions",
];

/// `EXPIRE_AFTER = 6.months.seconds`.
pub const EXPIRE_AFTER: i64 = 15_778_476;

/// `FEATURES`; `FeatureUsageTracker.for` raises `ArgumentError` for anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    Follow,
}

impl Feature {
    pub fn name(self) -> &'static str {
        match self {
            Self::Follow => "follow",
        }
    }
}

/// `key_at`: the counters of the UTC day of `at_time`.
pub fn key_at(feature: Feature, at_time: DateTime<Utc>) -> String {
    let beginning_of_day = at_time
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .expect("midnight exists")
        .and_utc()
        .timestamp();
    format!(
        "activity:feature_usage:{}:{beginning_of_day}",
        feature.name()
    )
}

/// The hash field `increment` counts `reference` under.
pub fn field(reference: Option<&str>) -> &str {
    reference
        .filter(|reference| REF_VALUES.contains(reference))
        .unwrap_or("unknown")
}

/// `FeatureUsageTracker.for(feature).increment(ref)`.
pub async fn increment(
    redis: &mut redis::aio::ConnectionManager,
    feature: Feature,
    reference: Option<&str>,
    now: DateTime<Utc>,
) -> redis::RedisResult<()> {
    let key = key_at(feature, now);
    redis::cmd("HINCRBY")
        .arg(&key)
        .arg(field(reference))
        .arg(1)
        .query_async::<i64>(redis)
        .await?;
    redis::cmd("EXPIRE")
        .arg(&key)
        .arg(EXPIRE_AFTER)
        .query_async::<i64>(redis)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn counts_known_references_per_utc_day() {
        let at = Utc.with_ymd_and_hms(2026, 3, 4, 23, 59, 59).unwrap();
        assert_eq!(
            key_at(Feature::Follow, at),
            "activity:feature_usage:follow:1772582400"
        );
        assert_eq!(field(Some("hover_card")), "hover_card");
        assert_eq!(field(Some("HOVER_CARD")), "unknown");
        assert_eq!(field(None), "unknown");
    }
}
