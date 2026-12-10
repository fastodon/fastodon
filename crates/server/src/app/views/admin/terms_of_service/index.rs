use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub struct Live<'a> {
    pub effective: bool,
    pub effective_time: Option<&'a str>,
    pub published_time: &'a str,
    pub notified_time: Option<&'a str>,
    pub notify_link: &'a str,
    pub text_html: &'a str,
    pub changelog_html: &'a str,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub live: Option<Live<'a>>,
    pub create_link: &'a str,
}

pub fn page_title(locale: &str) -> String {
    super::page_title(locale)
}

pub fn render(view: &Index<'_>) -> String {
    let Some(live) = &view.live else {
        return format!(
            "<p class=\"lead\">{}</p>\n<div class=\"content__heading__actions\">\n{}\n</div>\n",
            t(
                view.locale,
                "admin.terms_of_service.no_terms_of_service_html"
            ),
            view.create_link
        );
    };

    let state = match (live.effective, live.effective_time) {
        (true, _) | (_, None) => escape_once_html(t(view.locale, "admin.terms_of_service.live")),
        (false, Some(time)) => t_with(
            view.locale,
            "admin.terms_of_service.going_live_on_html",
            &[("date", time)],
        ),
    };

    let notified = match live.notified_time {
        Some(time) => format!(
            "<span>\n{}\n</span>\n",
            t_with(
                view.locale,
                "admin.terms_of_service.notified_on_html",
                &[("date", time)],
            )
        ),
        None => format!("{}\n", live.notify_link),
    };

    format!(
        "<div class=\"admin__terms-of-service__container\">\n\
         <div class=\"admin__terms-of-service__container__header\">\n\
         <div class=\"dot-indicator success\">\n<div class=\"dot-indicator__indicator\"></div>\n\
         <span>\n{state}\n</span>\n</div>\n\u{b7}\n<span>\n{}\n</span>\n\u{b7}\n{notified}</div>\n\
         <div class=\"admin__terms-of-service__container__body\">\n<div class=\"prose\">\n{}\n</div>\n\
         </div>\n</div>\n<hr class=\"spacer\">\n<h2 class=\"heading-medium\">{}</h2>\n\
         <div class=\"prose\">\n{}\n</div>\n",
        t_with(
            view.locale,
            "admin.terms_of_service.published_on_html",
            &[("date", live.published_time)],
        ),
        live.text_html,
        escape_once_html(t(view.locale, "admin.terms_of_service.changelog")),
        live.changelog_html,
    )
}
