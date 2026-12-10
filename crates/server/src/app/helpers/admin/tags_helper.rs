pub const MODERATION_STATUSES: [&str; 7] = [
    "reviewed",
    "review_requested",
    "unreviewed",
    "trendable",
    "not_trendable",
    "usable",
    "not_usable",
];

pub fn admin_tags_moderation_options<F>(mut translate: F) -> Vec<(String, &'static str)>
where
    F: FnMut(&str) -> String,
{
    MODERATION_STATUSES
        .into_iter()
        .map(|status| {
            (
                translate(&format!("admin.tags.moderation.{status}")),
                status,
            )
        })
        .collect()
}
