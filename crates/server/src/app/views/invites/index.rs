use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    pub form: &'a str,
    pub items: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "invites.title")
}

pub fn render(view: &Index<'_>) -> String {
    format!(
        "<p>{}</p>\n{}<hr class=\"spacer\">\n<div class=\"simple_form\">\n\
         <table class=\"table table--invites\">\n<thead>\n<tr>\n<th></th>\n<th>{}</th>\n\
         <th>{}</th>\n<th></th>\n</tr>\n</thead>\n<tbody>\n{}\n</tbody>\n</table>\n</div>\n",
        escape_once_html(t(view.locale, "invites.prompt")),
        view.form,
        escape_once_html(t(view.locale, "invites.table.uses")),
        escape_once_html(t(view.locale, "invites.table.expires_at")),
        view.items.concat()
    )
}
