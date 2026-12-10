use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    pub filters: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "filters.index.title")
}

pub fn heading_actions(locale: &str, new_filter_path: &str) -> String {
    format!(
        "{}\n",
        crate::vendor::action_view::link_to(
            Some(&crate::vendor::action_view::Content::text(t(
                locale,
                "filters.new.title"
            ))),
            new_filter_path,
            &[(
                "class".to_owned(),
                crate::vendor::action_view::AttrValue::str("button")
            )],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    if view.filters.is_empty() {
        return format!(
            "<div class=\"muted-hint center-text\">{}</div>\n",
            escape_once_html(t(view.locale, "filters.index.empty"))
        );
    }

    format!(
        "<div class=\"applications-list\">\n{}\n</div>\n",
        view.filters.concat()
    )
}
