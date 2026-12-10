use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_navigation::{render_links, Item, Request};

pub struct Links<'a> {
    pub locale: &'a str,
    pub current_path: &'a str,
    pub index_path: &'a str,
    pub draft_path: &'a str,
    pub history_path: &'a str,
    pub assets: &'a Assets,
}

pub fn render(view: &Links<'_>) -> String {
    let items = vec![
        Item::new(
            "current",
            format!(
                "{}{}",
                material_symbol(view.assets, "description"),
                escape_once_html(t(view.locale, "admin.terms_of_service.current"))
            ),
            Some(view.index_path.to_owned()),
        ),
        Item::new(
            "draft",
            format!(
                "{}{}",
                material_symbol(view.assets, "description"),
                escape_once_html(t(view.locale, "admin.terms_of_service.draft"))
            ),
            Some(view.draft_path.to_owned()),
        ),
        Item::new(
            "previous",
            format!(
                "{}{}",
                material_symbol(view.assets, "history"),
                escape_once_html(t(view.locale, "admin.terms_of_service.history"))
            ),
            Some(view.history_path.to_owned()),
        ),
    ];

    format!(
        "<div class=\"content__heading__tabs\">\n{}</div>\n",
        render_links(&items, &Request::new(view.current_path.to_owned()))
    )
}
