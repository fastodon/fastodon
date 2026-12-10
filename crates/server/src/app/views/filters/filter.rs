use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Filter<'a> {
    pub locale: &'a str,
    pub title: &'a str,
    pub edit_path: &'a str,
    pub delete_path: &'a str,
    pub expired: bool,
    pub expires: bool,
    pub expires_at_title: &'a str,
    pub expires_distance: &'a str,
    pub keyword_count: i64,
    pub keywords: &'a str,
    pub status_count: i64,
    pub contexts: &'a str,
    pub assets: &'a Assets,
    pub edit_link: &'a str,
    pub delete_link: &'a str,
}

fn permission(icon: &str, title: String, detail: String) -> String {
    format!(
        "<li class=\"permissions-list__item\">\n<div class=\"permissions-list__item__icon\">\n{icon}\n</div>\n\
         <div class=\"permissions-list__item__text\">\n\
         <div class=\"permissions-list__item__text__title\">\n{title}\n</div>\n\
         <div class=\"permissions-list__item__text__type\">\n{detail}\n</div>\n</div>\n</li>\n"
    )
}

pub fn render(view: &Filter<'_>) -> String {
    let class = if view.expired {
        "filters-list__item expired"
    } else {
        "filters-list__item"
    };

    let expiration = if view.expires {
        let body = if view.expired {
            escape_once_html(t(view.locale, "invites.expired"))
        } else {
            escape_once_html(&t_with(
                view.locale,
                "filters.index.expires_in",
                &[("distance", view.expires_distance)],
            ))
        };
        format!(
            "<div class=\"expiration\" title=\"{}\">\n{body}\n</div>\n",
            escape_once_html(view.expires_at_title)
        )
    } else {
        String::new()
    };

    let mut permissions = String::new();
    if view.keyword_count > 0 {
        permissions.push_str(&permission(
            &material_symbol(view.assets, "format_paragraph"),
            escape_once_html(&t_count(
                view.locale,
                "filters.index.keywords",
                view.keyword_count,
            )),
            escape_once_html(view.keywords),
        ));
    }
    if view.status_count > 0 {
        permissions.push_str(&permission(
            &material_symbol(view.assets, "chat"),
            escape_once_html(&t_count(
                view.locale,
                "filters.index.statuses",
                view.status_count,
            )),
            escape_once_html(&t_count(
                view.locale,
                "filters.index.statuses_long",
                view.status_count,
            )),
        ));
    }

    format!(
        "<div class=\"{class}\">\n<a class=\"filters-list__item__title\" href=\"{}\">{}\n{expiration}</a>\
         <div class=\"filters-list__item__permissions\">\n<ul class=\"permissions-list\">\n{permissions}</ul>\n</div>\n\
         <div class=\"filters-list__item__action-bar\">\n<div class=\"filters-list__item__meta\">\n{}\n</div>\n\
         <div class=\"filters-list__item__actions\">\n{}\n{}\n</div>\n</div>\n</div>\n",
        escape_once_html(view.edit_path),
        escape_once_html(view.title),
        escape_once_html(&t_with(
            view.locale,
            "filters.index.contexts",
            &[("contexts", view.contexts)],
        )),
        view.edit_link,
        view.delete_link
    )
}
