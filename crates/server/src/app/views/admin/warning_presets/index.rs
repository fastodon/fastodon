use crate::app::views::admin::warning_presets::DOM_CLASS;
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Form, Record};

pub struct Index<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub can_create: bool,
    pub error_messages: &'a str,
    pub fields: &'a str,
    pub items: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.warning_presets.title")
}

pub fn render(view: &Index<'_>) -> String {
    let mut out = String::new();

    if view.can_create {
        let body = format!(
            "{}\n{}\n<div class=\"actions\">\n{}\n</div>\n",
            view.error_messages,
            view.fields,
            simple_form::button(
                "button",
                t(view.locale, "admin.warning_presets.add_new"),
                "submit"
            )
        );
        out.push_str(&simple_form::form_for(
            &Form {
                record: Record::Model {
                    dom_class: DOM_CLASS,
                    persisted_id: None,
                },
                as_name: None,
                url: view.url,
                html: Vec::new(),
                authenticity_token: view.authenticity_token,
            },
            &body,
        ));
        out.push_str("<hr class=\"spacer\">\n");
    }

    if view.items.is_empty() {
        out.push_str(&format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.warning_presets.empty"))
        ));
    } else {
        out.push_str(&format!(
            "<div class=\"announcements-list\">\n{}\n</div>\n",
            view.items.concat()
        ));
    }

    out
}
