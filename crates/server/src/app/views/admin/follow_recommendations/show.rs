use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::follow_recommendations::RELATIONSHIP_FILTER_KEYS;
use crate::app::views::admin::ip_blocks::index::batch_button;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Show<'a> {
    pub locale: &'a str,
    pub path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub carried: &'a [(String, String)],
    pub languages: &'a [(String, String)],
    pub language: &'a str,
    pub status_links: &'a [String],
    pub suppressed: bool,
    pub can_suppress: bool,
    pub can_unsuppress: bool,
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.follow_recommendations.title")
}

pub fn render(view: &Show<'_>) -> String {
    let options: String = view
        .languages
        .iter()
        .map(|(label, value)| {
            let mut attributes = Vec::new();
            if value == view.language {
                attributes.push(("selected".to_owned(), AttrValue::str("selected")));
            }
            attributes.push(("value".to_owned(), AttrValue::str(value)));
            action_view::tag("option", Some(&Content::text(label)), &attributes)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let select = action_view::tag(
        "select",
        Some(&Content::safe(options)),
        &[
            ("name".to_owned(), AttrValue::str("language")),
            ("id".to_owned(), AttrValue::str("language")),
        ],
    );

    let statuses: String = view
        .status_links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();

    let filters = format!(
        "<div class=\"filters\">\n<div class=\"filter-subset filter-subset--with-select\">\n\
         <strong>{}</strong>\n<div class=\"input select select--languages optional\">\n{select}\n\
         </div>\n</div>\n<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{statuses}\
         </ul>\n</div>\n</div>\n",
        escape_once_html(t(view.locale, "admin.follow_recommendations.language")),
        escape_once_html(t(view.locale, "admin.follow_recommendations.status"))
    );

    let mut actions = String::new();
    if !view.suppressed && view.can_suppress {
        actions.push_str(&format!(
            "{}\n",
            batch_button(
                view.locale,
                view.assets,
                "close",
                t(view.locale, "admin.follow_recommendations.suppress"),
                "suppress"
            )
        ));
    }
    if view.suppressed && view.can_unsuppress {
        let body = format!(
            "{}{}",
            material_symbol(view.assets, "add"),
            escape_once_html(t(view.locale, "admin.follow_recommendations.unsuppress"))
        );
        actions.push_str(&format!(
            "{}\n",
            action_view::tag(
                "button",
                Some(&Content::safe(body)),
                &[
                    ("name".to_owned(), AttrValue::str("unsuppress")),
                    ("type".to_owned(), AttrValue::str("submit")),
                    ("class".to_owned(), AttrValue::str("table-action-link")),
                ],
            )
        ));
    }

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    let token = match view.authenticity_token {
        Some(token) => action_view::self_closing(
            "input",
            &[
                ("type".to_owned(), AttrValue::str("hidden")),
                ("name".to_owned(), AttrValue::str("authenticity_token")),
                ("value".to_owned(), AttrValue::str(token)),
            ],
        ),
        None => String::new(),
    };

    format!(
        "<p>{}</p>\n<hr class=\"spacer\">\n\
         <form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"get\">{}{filters}</form>\
         <form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">\
         <input type=\"hidden\" name=\"_method\" value=\"patch\" />{token}\
         {}<div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{actions}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        t(view.locale, "admin.follow_recommendations.description_html"),
        escape_once_html(view.path),
        crate::app::views::admin::trends::builder_carried_hidden(
            &RELATIONSHIP_FILTER_KEYS,
            view.carried
        ),
        escape_once_html(view.path),
        crate::app::views::admin::trends::carried_hidden(&RELATIONSHIP_FILTER_KEYS, view.carried),
        view.pagination
    )
}
