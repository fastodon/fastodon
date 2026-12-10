pub use crate::app::views::admin::export_domain_allows::new::{render, New};

use crate::app::views::views_i18n::title;

pub const TITLE_KEY: &str = "admin.export_domain_blocks.new.title";

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}
