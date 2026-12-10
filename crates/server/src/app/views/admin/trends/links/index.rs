use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::trends::links::FILTER_KEYS;
use crate::app::views::admin::trends::{batch_form, BatchForm, Button};
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.trends.links.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub search_url: &'a str,
    pub batch_path: &'a str,
    pub providers_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub page: &'a str,
    pub carried: &'a [(String, String)],
    pub locales: &'a [(String, String)],
    pub selected_locale: Option<&'a str>,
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
    let select = action_view::tag(
        "select",
        Some(&Content::safe(format!(
            "<option value=\"\" label=\" \"></option>\n{}",
            options.join("\n")
        ))),
        &[
            ("name".to_owned(), AttrValue::str("locale")),
            ("id".to_owned(), AttrValue::str("locale")),
        ],
    );

    let trending: String = view
        .trending_links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();

    let back = action_view::link_to(
        Some(&Content::safe(format!(
            "{}\n{}\n",
            escape_once_html(t(view.locale, "admin.trends.preview_card_providers.title")),
            material_symbol(view.assets, "chevron_right")
        ))),
        view.providers_path,
        &[],
    );

    let buttons = [
        Button {
            name: "approve",
            icon: "check",
            label: t(view.locale, "admin.trends.links.allow"),
            confirm: t(view.locale, "admin.trends.links.confirm_allow"),
        },
        Button {
            name: "approve_providers",
            icon: "check",
            label: t(view.locale, "admin.trends.links.allow_provider"),
            confirm: t(view.locale, "admin.trends.links.confirm_allow_provider"),
        },
        Button {
            name: "reject",
            icon: "close",
            label: t(view.locale, "admin.trends.links.disallow"),
            confirm: t(view.locale, "admin.trends.links.confirm_disallow"),
        },
        Button {
            name: "reject_providers",
            icon: "close",
            label: t(view.locale, "admin.trends.links.disallow_provider"),
            confirm: t(view.locale, "admin.trends.links.confirm_disallow_provider"),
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
         <div class=\"input select optional\">\n{select}\n</div>\n</div>\n\
         <div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{trending}</ul>\n</div>\n\
         <div class=\"back-link\">\n{back}</div>\n</div>\n</form>{}",
        t(view.locale, "admin.trends.links.description_html"),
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
