use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    pub filter_links: &'a [String],
    pub prompt: bool,
    pub form: &'a str,
    pub items: &'a [String],
    pub pagination: &'a str,
    pub deactivate_all_link: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.invites.title")
}

pub fn render(view: &Index<'_>) -> String {
    let filters: String = view
        .filter_links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();

    let form = if view.prompt {
        format!(
            "<p>{}</p>\n{}<hr class=\"spacer\">\n",
            escape_once_html(t(view.locale, "invites.prompt")),
            view.form
        )
    } else {
        String::new()
    };

    let deactivate = if view.deactivate_all_link.is_empty() {
        String::new()
    } else {
        format!("{}\n", view.deactivate_all_link)
    };

    format!(
        "<div class=\"filters\">\n<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n\
         {filters}</ul>\n</div>\n</div>\n<hr class=\"spacer\">\n{form}\
         <div class=\"table-wrapper simple_form\">\n<table class=\"table table--invites\">\n\
         <thead>\n<tr>\n<th></th>\n<th></th>\n<th>{}</th>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n\
         <tbody>\n{}\n</tbody>\n</table>\n</div>\n{}\n{deactivate}",
        escape_once_html(t(view.locale, "admin.invites.filter.title")),
        escape_once_html(t(view.locale, "invites.table.uses")),
        escape_once_html(t(view.locale, "invites.table.expires_at")),
        view.items.concat(),
        view.pagination
    )
}
