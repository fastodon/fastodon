use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count_or, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.announcements.preview.title";

pub struct Preview<'a> {
    pub locale: &'a str,
    pub user_count: i64,
    pub display_count: &'a str,
    pub text_html: &'a str,
    pub test_path: &'a str,
    pub distribution_path: &'a str,
    pub email: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn heading_actions(locale: &str, assets: &Assets, announcements_path: &str) -> String {
    let link = action_view::link_to(
        Some(&Content::safe(format!(
            "{}\n{}\n",
            material_symbol(assets, "chevron_left"),
            escape_once_html(t(locale, "admin.announcements.back"))
        ))),
        announcements_path,
        &[],
    );
    format!("<div class=\"back-link\">\n{link}</div>\n")
}

pub fn render(view: &Preview<'_>) -> String {
    let explanation = t_count_or(
        view.locale,
        "admin.announcements.preview.explanation_html",
        view.user_count,
    )
    .replace("%{display_count}", view.display_count);

    let send_preview = action_view::link_to(
        Some(&Content::text(t_with(
            view.locale,
            "admin.terms_of_service.preview.send_preview",
            &[("email", view.email)],
        ))),
        view.test_path,
        &[
            (
                "class".to_owned(),
                AttrValue::str("button button-secondary"),
            ),
            ("method".to_owned(), AttrValue::str("post")),
        ],
    );

    let send_all = action_view::link_to(
        Some(&Content::text(
            t_count_or(
                view.locale,
                "admin.terms_of_service.preview.send_to_all",
                view.user_count,
            )
            .replace("%{display_count}", view.display_count),
        )),
        view.distribution_path,
        &[
            ("class".to_owned(), AttrValue::str("button")),
            (
                "data-confirm".to_owned(),
                AttrValue::str(t(view.locale, "admin.reports.are_you_sure")),
            ),
            ("method".to_owned(), AttrValue::str("post")),
        ],
    );

    format!(
        "<div class=\"flash-message info\">{}</div>\n<p class=\"lead\">\n{explanation}\n</p>\n\
         <div class=\"prose\">\n{}\n</div>\n<hr class=\"spacer\">\n\
         <div class=\"content__heading__actions\">\n{send_preview}\n{send_all}\n</div>\n",
        escape_once_html(t(view.locale, "admin.announcements.preview.disclaimer")),
        view.text_html
    )
}
