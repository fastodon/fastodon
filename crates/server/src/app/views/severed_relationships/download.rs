use crate::app::views::views_i18n::{t, t_count_or};
use crate::config::propshaft::Assets;

pub fn render(locale: &str, assets: &Assets, count: i64, link: &str) -> String {
    if count == 0 {
        t(locale, "generic.none").to_owned()
    } else {
        crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            assets,
            "download",
            &t_count_or(locale, "severed_relationships.download", count),
            link,
            &[],
        )
    }
}
