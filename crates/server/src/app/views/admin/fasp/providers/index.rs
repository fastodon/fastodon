use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub const TITLE_KEY: &str = "admin.fasp.providers.title";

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

    let header = |key: &str| {
        format!(
            "<th>{}</th>\n",
            escape_once_html(t(view.locale, &format!("admin.fasp.providers.{key}")))
        )
    };

    format!(
        "<hr class=\"spacer\">\n<div class=\"table-wrapper\">\n\
         <table class=\"table\" id=\"providers\">\n<thead>\n<tr>\n{}{}{}<th></th>\n</tr>\n</thead>\n\
         <tbody>\n{}\n</tbody>\n</table>\n</div>\n",
        header("name"),
        header("base_url"),
        header("status"),
        view.items.concat(),
    )
}
