use crate::app::views::views_i18n::{t_with, title};

pub struct Index<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    pub warnings: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.strikes")
}

pub fn render(view: &Index<'_>) -> String {
    format!(
        "<p>{}</p>\n{}\n",
        t_with(
            view.locale,
            "disputes.strikes.description_html",
            &[("instance", view.domain)],
        ),
        view.warnings.concat()
    )
}
