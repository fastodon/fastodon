use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view;
use crate::vendor::simple_navigation::{render_links, Item, Request};

pub const ITEMS: [(&str, &str, &str); 8] = [
    ("branding", "edit", "admin.settings.branding.title"),
    ("about", "description", "admin.settings.about.title"),
    (
        "registrations",
        "group",
        "admin.settings.registrations.title",
    ),
    ("discovery", "search", "admin.settings.discovery.title"),
    ("external", "globe", "admin.settings.external.title"),
    ("crawlers", "robot", "admin.settings.crawlers.title"),
    (
        "content_retention",
        "history",
        "admin.settings.content_retention.title",
    ),
    ("appearance", "computer", "admin.settings.appearance.title"),
];

pub fn path(key: &str) -> String {
    format!("/admin/settings/{key}")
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
            Item::new(key, name, Some(path(key)))
        })
        .collect();

    format!(
        "<div class=\"content__heading__tabs\">\n{}</div>\n",
        render_links(&items, &Request::new(view.current_path.to_owned()))
    )
}
