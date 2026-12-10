use crate::app::views::views_i18n::{t, t_count_or};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Show<'a> {
    pub locale: &'a str,
    pub import_type: &'a str,
    pub likely_mismatched: bool,
    pub missing_status: bool,
    pub overwrite: bool,
    pub original_filename: &'a str,
    pub total_items: i64,
    pub cancel_path: &'a str,
    pub confirm_path: &'a str,
}

pub fn page_title(locale: &str, import_type: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(t(locale, &format!("imports.titles.{import_type}")))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut warnings = String::new();
    if view.likely_mismatched {
        warnings.push_str(&format!(
            "<div class=\"flash-message warning\">{}</div>\n",
            escape_once_html(t(view.locale, "imports.mismatched_types_warning"))
        ));
    }
    if view.missing_status {
        warnings.push_str(&format!(
            "<div class=\"flash-message warning\">{}</div>\n",
            escape_once_html(t(view.locale, "imports.errors.status_not_found_warning"))
        ));
    }

    let scope = if view.overwrite {
        "imports.overwrite_preambles"
    } else {
        "imports.preambles"
    };
    let preamble = t_count_or(
        view.locale,
        &format!("{scope}.{}_html", view.import_type),
        view.total_items,
    )
    .replace("%{filename}", &escape_once_html(view.original_filename));

    format!(
        "{warnings}<p class=\"hint\">{preamble}</p>\n<div class=\"simple_form\">\n\
         <div class=\"actions\">\n{}\n{}\n</div>\n</div>\n",
        action_view::link_to(
            Some(&Content::text(t(view.locale, "generic.cancel"))),
            view.cancel_path,
            &[
                (
                    "class".to_owned(),
                    AttrValue::str("button button-secondary")
                ),
                ("method".to_owned(), AttrValue::str("delete")),
            ],
        ),
        action_view::link_to(
            Some(&Content::text(t(view.locale, "generic.confirm"))),
            view.confirm_path,
            &[
                ("class".to_owned(), AttrValue::str("button")),
                ("method".to_owned(), AttrValue::str("post")),
            ],
        ),
    )
}
