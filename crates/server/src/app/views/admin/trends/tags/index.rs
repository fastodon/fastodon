use crate::app::views::admin::trends::tags::FILTER_KEYS;
use crate::app::views::admin::trends::{batch_form, review_filters, BatchForm, Button};
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;

pub const TITLE_KEY: &str = "admin.trends.tags.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub page: &'a str,
    pub carried: &'a [(String, String)],
    pub review_links: &'a [String],
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn render(view: &Index<'_>) -> String {
    let buttons = [
        Button {
            name: "approve",
            icon: "check",
            label: t(view.locale, "admin.trends.allow"),
            confirm: t(view.locale, "admin.trends.confirm_allow"),
        },
        Button {
            name: "reject",
            icon: "close",
            label: t(view.locale, "admin.trends.disallow"),
            confirm: t(view.locale, "admin.trends.confirm_disallow"),
        },
    ];

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "<p>{}</p>\n<hr class=\"spacer\">\n<div class=\"filters\">\n{}</div>\n{}",
        t(view.locale, "admin.trends.tags.description_html"),
        review_filters(view.locale, view.review_links),
        batch_form(
            &BatchForm {
                assets: view.assets,
                action: view.batch_path,
                authenticity_token: view.authenticity_token,
                page: view.page,
                carried: view.carried,
                pagination: view.pagination,
            },
            &FILTER_KEYS,
            &buttons,
            &body,
        ),
    )
}
