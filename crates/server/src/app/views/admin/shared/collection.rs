use crate::app::helpers::application_helper::material_symbol;
use crate::app::helpers::application_helper::{conditional_link_to_branch, ConditionalLink};
use crate::app::views::views_i18n::{t, t_count};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Tag<'a> {
    pub admin_path: &'a str,
    pub formatted_name: &'a str,
}

pub struct Collection<'a> {
    pub locale: &'a str,
    pub tag: Option<Tag<'a>>,
    pub name: &'a str,
    pub description: &'a str,
    pub can_show: bool,
    pub current_page: bool,
    pub admin_path: &'a str,
    pub created_at_iso8601: &'a str,
    pub created_at_label: &'a str,
    pub sensitive: bool,
    pub accepted_items_count: i64,
    pub public_path: &'a str,
    pub assets: &'a Assets,
}

pub fn render(view: &Collection<'_>) -> String {
    let prepend = view
        .tag
        .as_ref()
        .map(|tag| {
            format!(
                "<div class=\"status__prepend\">\n<a href=\"{}\">{}</a>\n</div>\n",
                escape_once_html(tag.admin_path),
                escape_once_html(tag.formatted_name)
            )
        })
        .unwrap_or_default();

    let stamp = format!(
        "<time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>",
        escape_once_html(view.created_at_iso8601),
        escape_once_html(view.created_at_label),
        escape_once_html(view.created_at_label)
    );

    let datetime = match conditional_link_to_branch(view.can_show, view.current_page, true) {
        ConditionalLink::Link => format!(
            "<a class=\"detailed-status__datetime\" href=\"{}\">{stamp}</a>",
            escape_once_html(view.admin_path)
        ),
        _ => format!("<span class=\"detailed-status__datetime\">{stamp}</span>"),
    };

    let sensitive = if view.sensitive {
        format!(
            "&nbsp;\u{b7}\n{}\n{}\n",
            material_symbol(view.assets, "visibility_off"),
            escape_once_html(t(view.locale, "stream_entries.sensitive_content"))
        )
    } else {
        String::new()
    };

    format!(
        "<div class=\"status__card\">\n{prepend}\
         <div class=\"status__content\">\n<h6>{}</h6>\n<p>{}</p>\n</div>\n\
         <div class=\"detailed-status__meta\">\n{datetime}{sensitive}&nbsp;\u{b7}\n{}\n&nbsp;\u{b7}\n\
         <a class=\"detailed-status__link\" target=\"blank\" rel=\"noopener\" href=\"{}\">{}\n</a></div>\n</div>\n",
        escape_once_html(view.name),
        escape_once_html(view.description),
        escape_once_html(&t_count(
            view.locale,
            "admin.collections.number_of_accounts",
            view.accepted_items_count
        )),
        escape_once_html(view.public_path),
        escape_once_html(t(view.locale, "admin.collections.view_publicly")),
    )
}
