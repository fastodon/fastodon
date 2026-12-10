use crate::app::views::admin::trends::statuses::FILTER_KEYS;
use crate::app::views::admin::trends::{batch_form, BatchForm, Button};
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.trends.statuses.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub search_url: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub page: &'a str,
    pub carried: &'a [(String, String)],
    pub locales: &'a [(String, String)],
    pub selected_locale: Option<&'a str>,
    pub locales_disabled: bool,
    pub trending_links: &'a [String],
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn render(view: &Index<'_>) -> String {
    let mut options: Vec<String> = Vec::new();
    for (label, value) in view.locales {
        let mut attributes = Vec::new();
        if view.selected_locale == Some(value.as_str()) {
            attributes.push(("selected".to_owned(), AttrValue::str("selected")));
        }
        attributes.push(("value".to_owned(), AttrValue::str(value)));
        options.push(action_view::tag(
            "option",
            Some(&Content::text(label)),
            &attributes,
        ));
    }
    let mut select_attributes = Vec::new();
    if view.locales_disabled {
        select_attributes.push(("disabled".to_owned(), AttrValue::Boolean(true)));
    }
    select_attributes.push(("name".to_owned(), AttrValue::str("locale")));
    select_attributes.push(("id".to_owned(), AttrValue::str("locale")));
    let select = action_view::tag(
        "select",
        Some(&Content::safe(format!(
            "<option value=\"\" label=\" \"></option>\n{}",
            options.join("\n")
        ))),
        &select_attributes,
    );

    let trending: String = view
        .trending_links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();

    let buttons = [
        Button {
            name: "approve",
            icon: "check",
            label: t(view.locale, "admin.trends.statuses.allow"),
            confirm: t(view.locale, "admin.trends.statuses.confirm_allow"),
        },
        Button {
            name: "approve_accounts",
            icon: "check",
            label: t(view.locale, "admin.trends.statuses.allow_account"),
            confirm: t(view.locale, "admin.trends.statuses.confirm_allow_account"),
        },
        Button {
            name: "reject",
            icon: "close",
            label: t(view.locale, "admin.trends.statuses.disallow"),
            confirm: t(view.locale, "admin.trends.statuses.confirm_disallow"),
        },
        Button {
            name: "reject_accounts",
            icon: "close",
            label: t(view.locale, "admin.trends.statuses.disallow_account"),
            confirm: t(
                view.locale,
                "admin.trends.statuses.confirm_disallow_account",
            ),
        },
    ];

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "<p>{}</p>\n<hr class=\"spacer\">\n\
         <form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"get\">{}<div class=\"filters\">\n\
         <div class=\"filter-subset filter-subset--with-select\">\n<strong>{}</strong>\n\
         <div class=\"input select select--languages optional\">\n{select}\n</div>\n</div>\n\
         <div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{trending}</ul>\n</div>\n\
         </div>\n</form>{}",
        t(view.locale, "admin.trends.statuses.description_html"),
        escape_once_html(view.search_url),
        crate::app::views::admin::shared::hidden_filters::render(&FILTER_KEYS, view.carried),
        escape_once_html(t(view.locale, "admin.follow_recommendations.language")),
        escape_once_html(t(view.locale, "admin.trends.trending")),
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
