use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html};
use crate::vendor::simple_navigation::{render_links, Item, Request};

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
    let items: Vec<Item> = ITEMS
        .iter()
        .map(|(key, icon, label)| {
            let name = format!(
                "{}{}",
                material_symbol(view.assets, icon),
                action_view::escape_once_html(t(view.locale, label))
            );
            Item::new(key, name, Some(path(key).to_owned()))
        })
        .collect();

    format!(
        "<div class=\"content__heading__tabs\">\n{}</div>\n",
        render_links(&items, &Request::new(view.current_path.to_owned()))
    )
}

pub fn heading(title: &str, links: &str) -> String {
    format!("<h1>{}</h1>\n{links}\n", escape_once_html(title))
}
