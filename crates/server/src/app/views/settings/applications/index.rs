use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Entry<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub scopes: &'a [(String, String)],
    pub delete_link: &'a str,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub entries: &'a [Entry<'a>],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "doorkeeper.applications.index.title")
}

pub fn heading_actions(locale: &str, new_path: &str) -> String {
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(
                locale,
                "doorkeeper.applications.index.new"
            ))),
            new_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    if view.entries.is_empty() {
        return format!(
            "<div class=\"muted-hint center-text\">{}</div>\n{}\n",
            escape_once_html(t(view.locale, "doorkeeper.applications.index.empty")),
            view.pagination
        );
    }

    let rows: String = view
        .entries
        .iter()
        .map(|entry| {
            let badges: String = entry
                .scopes
                .iter()
                .map(|(scope, description)| {
                    format!(
                        "{}\n",
                        action_view::tag(
                            "samp",
                            Some(&Content::text(scope)),
                            &[
                                ("class".to_owned(), AttrValue::str("information-badge")),
                                // An HTML-safe value goes into the attribute unescaped.
                                ("title".to_owned(), AttrValue::safe(description.as_str())),
                            ],
                        )
                    )
                })
                .collect();
            format!(
                "<tr>\n<td>{}</td>\n<th>\n{badges}</th>\n<td>\n{}\n</td>\n</tr>\n",
                action_view::link_to(Some(&Content::text(entry.name)), entry.path, &[]),
                entry.delete_link
            )
        })
        .collect();

    format!(
        "<div class=\"table-wrapper\">\n<table class=\"table\">\n<thead>\n<tr>\n\
         <th>{}</th>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n<tbody>\n{rows}</tbody>\n\
         </table>\n</div>\n{}\n",
        escape_once_html(t(view.locale, "doorkeeper.applications.index.application")),
        escape_once_html(t(view.locale, "doorkeeper.applications.index.scopes")),
        view.pagination
    )
}
