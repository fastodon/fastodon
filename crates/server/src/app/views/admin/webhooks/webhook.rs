use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Webhook<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub path: &'a str,
    pub assets: &'a Assets,
    pub enabled: bool,
    pub events: &'a [String],
    pub edit_link: &'a str,
    pub delete_link: &'a str,
}

pub fn status_badge(locale: &str, enabled: bool) -> String {
    let (class, key) = if enabled {
        ("positive-hint", "admin.webhooks.enabled")
    } else {
        ("negative-hint", "admin.webhooks.disabled")
    };
    action_view::tag(
        "span",
        Some(&Content::text(t(locale, key))),
        &[("class".to_owned(), AttrValue::str(class))],
    )
}

pub fn events_abbr(locale: &str, events: &[String]) -> String {
    action_view::tag(
        "abbr",
        Some(&Content::text(t_count(
            locale,
            "admin.webhooks.enabled_events",
            events.len() as i64,
        ))),
        &[("title".to_owned(), AttrValue::Str(events.join(", ")))],
    )
}

pub fn render(view: &Webhook<'_>) -> String {
    let title = action_view::link_to(
        Some(&Content::safe(format!(
            "{}\n{}\n",
            material_symbol(view.assets, "inbox"),
            escape_once_html(view.url)
        ))),
        view.path,
        &[(
            "class".to_owned(),
            AttrValue::str("announcements-list__item__title"),
        )],
    );

    format!(
        "<div class=\"applications-list__item\">\n{title}\
         <div class=\"announcements-list__item__action-bar\">\n\
         <div class=\"announcements-list__item__meta\">\n{}\n\u{b7}\n{}\n</div>\n\
         <div class=\"announcements-list__item__actions\">\n{}\n{}\n</div>\n</div>\n</div>\n",
        status_badge(view.locale, view.enabled),
        events_abbr(view.locale, view.events),
        view.edit_link,
        view.delete_link,
    )
}
