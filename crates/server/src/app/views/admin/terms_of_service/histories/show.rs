use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Entry<'a> {
    pub published_label: &'a str,
    pub version_path: Option<&'a str>,
    pub changelog_html: &'a str,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub entries: &'a [Entry<'a>],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.terms_of_service.history")
}

pub fn render(view: &Show<'_>) -> String {
    if view.entries.is_empty() {
        return format!(
            "<p>{}</p>\n",
            escape_once_html(t(view.locale, "admin.terms_of_service.no_history"))
        );
    }

    let items: String = view
        .entries
        .iter()
        .map(|entry| {
            let heading = match entry.version_path {
                Some(path) => format!(
                    "<a href=\"{}\">{}</a>",
                    escape_once_html(path),
                    escape_once_html(entry.published_label)
                ),
                None => escape_once_html(entry.published_label),
            };
            format!(
                "<li>\n<div class=\"admin__terms-of-service__history__item\">\n<h5>\n{heading}\n</h5>\n\
                 <div class=\"prose\">{}</div>\n</div>\n</li>\n",
                entry.changelog_html
            )
        })
        .collect();

    format!("<ol class=\"admin__terms-of-service__history\">\n{items}</ol>\n")
}
