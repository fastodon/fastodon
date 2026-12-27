pub mod accounts;
pub mod cache;
pub mod canonical_email_blocks;
pub mod domains;
pub mod email_domain_blocks;
pub mod emoji;
pub mod federation;
pub mod feeds;
pub mod ip_blocks;
pub mod maintenance;
pub mod media;
pub mod preview_cards;
pub mod search;
pub mod settings;
pub mod statuses;
pub mod upgrade;

/// `dry_run_mode_suffix`.
pub fn dry_run_suffix(dry_run: bool) -> &'static str {
    if dry_run {
        " (DRY RUN)"
    } else {
        ""
    }
}

/// `days.days.ago`, or none when the span doesn't fit.
pub fn days_before(
    days: f64,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<chrono::DateTime<chrono::Utc>> {
    let milliseconds = days * 86_400_000.0;
    if !milliseconds.is_finite() || milliseconds < i64::MIN as f64 || milliseconds > i64::MAX as f64
    {
        return None;
    }
    now.checked_sub_signed(chrono::TimeDelta::milliseconds(milliseconds as i64))
}
