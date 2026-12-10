use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub codes: &'a [String],
    pub return_to_app_url: Option<&'a str>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.two_factor_authentication")
}

pub fn render(view: &Index<'_>) -> String {
    let items: String = view
        .codes
        .iter()
        .map(|code| format!("<li><samp>{}</samp></li>\n", escape_once_html(code)))
        .collect();

    let resume = match view.return_to_app_url {
        Some(url) => format!(
            "<hr class=\"spacer\">\n<div class=\"simple_form\">\n{}\n</div>\n",
            action_view::link_to(
                Some(&Content::text(t(
                    view.locale,
                    "two_factor_authentication.resume_app_authorization"
                ))),
                url,
                &[("class".to_owned(), AttrValue::str("button button--block"))],
            )
        ),
        None => String::new(),
    };

    format!(
        "<p class=\"hint\">{}</p>\n<ol class=\"recovery-codes\">\n{items}</ol>\n{resume}",
        t(
            view.locale,
            "two_factor_authentication.recovery_instructions_html"
        ),
    )
}
