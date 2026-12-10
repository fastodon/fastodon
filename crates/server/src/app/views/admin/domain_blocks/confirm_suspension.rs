use crate::app::views::admin::domain_blocks::{DOM_CLASS, HIDDEN_KEYS, OBJECT_NAME};
use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Form, Record};

pub const TITLE_KEY: &str = "admin.domain_blocks.confirm_suspension.title";

pub struct ConfirmSuspension<'a> {
    pub locale: &'a str,
    pub id: Option<i64>,
    pub url: &'a str,
    pub cancel_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub unicode_domain: &'a str,
    pub values: &'a [(&'a str, String)],
    pub impact_report: &'a str,
}

pub fn page_title(locale: &str, unicode_domain: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, TITLE_KEY, &[("domain", unicode_domain)]))
    )
}

pub fn render(view: &ConfirmSuspension<'_>) -> String {
    let hidden: String = HIDDEN_KEYS
        .iter()
        .map(|key| {
            let value = view
                .values
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
                .unwrap_or_default();
            format!(
                "{}\n",
                action_view::self_closing(
                    "input",
                    &[
                        ("type".to_owned(), AttrValue::str("hidden")),
                        ("value".to_owned(), AttrValue::str(value)),
                        (
                            "name".to_owned(),
                            AttrValue::Str(format!("{OBJECT_NAME}[{key}]")),
                        ),
                        (
                            "id".to_owned(),
                            AttrValue::Str(format!("{OBJECT_NAME}_{key}")),
                        ),
                    ],
                )
            )
        })
        .collect();

    let bullet = |key: &str, class: Option<&str>| {
        let attributes = match class {
            Some(class) => vec![("class".to_owned(), AttrValue::str(class))],
            None => Vec::new(),
        };
        format!(
            "{}\n",
            action_view::tag(
                "li",
                Some(&Content::text(t(
                    view.locale,
                    &format!("admin.domain_blocks.confirm_suspension.{key}")
                ))),
                &attributes,
            )
        )
    };

    let cancel = action_view::link_to(
        Some(&Content::text(t(
            view.locale,
            "admin.domain_blocks.confirm_suspension.cancel",
        ))),
        view.cancel_path,
        &[(
            "class".to_owned(),
            AttrValue::str("button button-secondary"),
        )],
    );

    let confirm = submit_named(
        "confirm",
        t(
            view.locale,
            "admin.domain_blocks.confirm_suspension.confirm",
        ),
        "button button--dangerous",
    );

    let body = format!(
        "<p class=\"hint\">{}</p>\n<ul class=\"hint\">\n{}{}{}{}</ul>\n{hidden}\
         <hr class=\"spacer\">\n{}\n<div class=\"actions\">\n{cancel}\n{confirm}\n</div>\n",
        t_with(
            view.locale,
            "admin.domain_blocks.confirm_suspension.preamble_html",
            &[("domain", &escape_once_html(view.unicode_domain))],
        ),
        bullet("stop_communication", None),
        bullet("remove_all_data", None),
        bullet("undo_relationships", None),
        bullet("permanent_action", Some("negative-hint")),
        view.impact_report,
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: view.id,
            },
            as_name: None,
            url: view.url,
            html: vec![("method".to_owned(), AttrValue::str("post"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}

fn submit_named(name: &str, label: &str, extra_class: &str) -> String {
    let mut classes = vec!["btn".to_owned()];
    classes.extend(extra_class.split_ascii_whitespace().map(str::to_owned));
    action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("submit")),
            ("name".to_owned(), AttrValue::str(name)),
            ("value".to_owned(), AttrValue::str(label)),
            ("class".to_owned(), AttrValue::List(classes)),
            ("data-disable-with".to_owned(), AttrValue::str(label)),
        ],
    )
}
