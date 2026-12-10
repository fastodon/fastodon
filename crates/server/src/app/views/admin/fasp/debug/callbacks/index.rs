use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub const TITLE_KEY: &str = "admin.fasp.debug.callbacks.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub items: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn render(view: &Index<'_>) -> String {
    if view.items.is_empty() {
        return String::new();
    }

    let header = |key: &str| format!("<th>{}</th>\n", escape_once_html(t(view.locale, key)));

    format!(
        "<hr class=\"spacer\">\n<div class=\"table-wrapper\">\n<table class=\"table\">\n\
         <thead>\n<tr>\n{}{}{}{}{}<th></th>\n</tr>\n</thead>\n<tbody>\n{}\n</tbody>\n\
         </table>\n</div>\n",
        header("admin.fasp.providers.name"),
        header("admin.fasp.providers.base_url"),
        header("admin.fasp.debug.callbacks.ip"),
        header("admin.fasp.debug.callbacks.created_at"),
        header("admin.fasp.debug.callbacks.request_body"),
        view.items.concat(),
    )
}
