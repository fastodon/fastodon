use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub const BODY_CLASSES: &str = "app-body";

pub struct Show<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    pub redirect_path: &'a str,
    pub root_path: &'a str,
    pub logo: &'a str,
}

pub fn header_tags(redirect_path: &str) -> String {
    format!(
        "<meta content=\"noindex, noarchive\" name=\"robots\">\n<link href=\"{}\" rel=\"canonical\">\n",
        escape_once_html(redirect_path)
    )
}

pub fn render(view: &Show<'_>) -> String {
    let href = escape_once_html(view.redirect_path);
    format!(
        "<div class=\"redirect\">\n<div class=\"redirect__logo\">\n<a href=\"{}\">{}</a>\n</div>\n\
         <div class=\"redirect__message\">\n<h1>{}</h1>\n<p>{}</p>\n\
         <p><a rel=\"noopener\" href=\"{href}\">{href}</a></p>\n</div>\n</div>\n",
        escape_once_html(view.root_path),
        view.logo,
        escape_once_html(&t_with(
            view.locale,
            "redirects.title",
            &[("instance", view.domain)]
        )),
        escape_once_html(t(view.locale, "redirects.prompt"))
    )
}
