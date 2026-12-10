use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct StatusEdit<'a> {
    pub locale: &'a str,
    pub first: bool,
    pub created_at_iso8601: &'a str,
    pub created_at_label: &'a str,
    pub content: &'a str,
    pub sensitive: bool,
    pub assets: &'a Assets,
}

fn stamp(iso8601: &str, label: &str) -> String {
    format!(
        "<time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>",
        escape_once_html(iso8601),
        escape_once_html(label),
        escape_once_html(label)
    )
}

pub fn render(view: &StatusEdit<'_>) -> String {
    let heading = if view.first {
        t(view.locale, "admin.statuses.original_status")
    } else {
        t(view.locale, "admin.statuses.status_changed")
    };

    let sensitive = if view.sensitive {
        format!(
            "\u{b7}\n{}\n{}\n",
            material_symbol(view.assets, "visibility_off"),
            escape_once_html(t(view.locale, "stream_entries.sensitive_content"))
        )
    } else {
        String::new()
    };

    format!(
        "<li>\n<div class=\"history__entry\">\n<h5>\n{}\n\u{b7}\n{}\n</h5>\n\
         <div class=\"status\">\n{}\n\
         <div class=\"detailed-status__meta\">\n{}\n{sensitive}</div>\n</div>\n</div>\n</li>\n",
        escape_once_html(heading),
        stamp(view.created_at_iso8601, view.created_at_label),
        view.content,
        stamp(view.created_at_iso8601, view.created_at_label),
    )
}
