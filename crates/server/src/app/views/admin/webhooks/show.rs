use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::webhooks::webhook::{events_abbr, status_badge};
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.webhooks.title";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub enabled: bool,
    pub events: &'a [String],
    pub secret: &'a str,
    pub toggle_link: &'a str,
    pub rotate_link: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn heading(locale: &str, assets: &Assets, url: &str, edit_link: &str) -> String {
    format!(
        "<div class=\"content__heading__row\">\n<h1>\n<small>\n{}\n{}\n</small>\n{}\n</h1>\n\
         <div class=\"content__heading__actions\">\n{edit_link}\n</div>\n</div>\n",
        material_symbol(assets, "inbox"),
        escape_once_html(t(locale, "admin.webhooks.webhook")),
        escape_once_html(url)
    )
}

pub fn edit_action(locale: &str, edit_path: &str) -> String {
    action_view::link_to(
        Some(&Content::text(t(locale, "admin.webhooks.edit"))),
        edit_path,
        &[("class".to_owned(), AttrValue::str("button"))],
    )
}

pub fn render(view: &Show<'_>) -> String {
    format!(
        "<div class=\"table-wrapper\">\n<table class=\"table horizontal-table\">\n<tbody>\n\
         <tr>\n<th>{}</th>\n<td>\n{}\n{}\n</td>\n</tr>\n\
         <tr>\n<th>{}</th>\n<td>\n{}\n</td>\n</tr>\n\
         <tr>\n<th>{}</th>\n<td>\n<samp>{}</samp>\n{}\n</td>\n</tr>\n\
         </tbody>\n</table>\n</div>\n",
        escape_once_html(t(view.locale, "admin.webhooks.status")),
        status_badge(view.locale, view.enabled),
        view.toggle_link,
        escape_once_html(t(view.locale, "admin.webhooks.events")),
        events_abbr(view.locale, view.events),
        escape_once_html(t(view.locale, "admin.webhooks.secret")),
        escape_once_html(view.secret),
        view.rotate_link,
    )
}
