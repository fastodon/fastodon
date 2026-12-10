use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const ITEMS: [(&str, &str, &str); 2] = [
    ("providers", "database", "admin.fasp.providers.providers"),
    (
        "debug_callbacks",
        "repeat",
        "admin.fasp.debug.callbacks.title",
    ),
];

pub fn path(key: &str) -> &'static str {
    match key {
        "providers" => "/admin/fasp/providers",
        _ => "/admin/fasp/debug/callbacks",
    }
}

pub struct Links<'a> {
    pub locale: &'a str,
    pub current_path: &'a str,
    pub assets: &'a Assets,
}

pub fn render(view: &Links<'_>) -> String {
    let body: String = ITEMS
        .iter()
        .map(|(key, icon, label)| {
            let href = path(key);
            let mut attributes = vec![("id".to_owned(), AttrValue::str(*key))];
            if href == view.current_path {
                attributes.push((
                    "class".to_owned(),
                    AttrValue::str("selected simple-navigation-active-leaf"),
                ));
            }
            let name = format!(
                "{}{}",
                material_symbol(view.assets, icon),
                escape_once_html(t(view.locale, label))
            );
            action_view::link_to(Some(&Content::safe(name)), href, &attributes)
        })
        .collect();

    format!("<div class=\"content__heading__tabs\">\n<div>{body}</div></div>\n")
}

pub fn heading(title: &str, links: &str) -> String {
    format!("<h1>{}</h1>\n{links}\n", escape_once_html(title))
}
