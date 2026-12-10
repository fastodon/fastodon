use crate::app::views::views_i18n::{t_count_or, title};
use crate::vendor::action_view::escape_once_html;

pub struct Show<'a> {
    pub locale: &'a str,
    pub user_count: i64,
    pub display_count: &'a str,
    pub published_date: &'a str,
    pub changelog_html: &'a str,
    pub test_link: &'a str,
    pub distribution_link: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.terms_of_service.preview.title")
}

pub fn render(view: &Show<'_>) -> String {
    let explanation = crate::vendor::i18n::interpolate(
        &t_count_or(
            view.locale,
            "admin.terms_of_service.preview.explanation_html",
            view.user_count,
        ),
        &[
            ("display_count", escape_once_html(view.display_count)),
            ("date", escape_once_html(view.published_date)),
        ],
    );

    format!(
        "<p class=\"lead\">\n{explanation}\n</p>\n<div class=\"prose\">\n{}\n</div>\n\
         <hr class=\"spacer\">\n<div class=\"content__heading__actions\">\n{}\n{}\n</div>\n",
        view.changelog_html, view.test_link, view.distribution_link,
    )
}
