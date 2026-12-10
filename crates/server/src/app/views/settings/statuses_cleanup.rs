use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const PATH: &str = "/statuses_cleanup";
pub const OBJECT: &str = "account_statuses_cleanup_policy";

pub struct Show<'a> {
    pub locale: &'a str,
    pub token: Option<&'a str>,
    pub policy: &'a crate::models::account_statuses_cleanup_policy::CleanupPolicy,
    pub min_status_age_errors: &'a [String],
    pub min_favs_errors: &'a [String],
    pub min_reblogs_errors: &'a [String],
}

fn boolean(name: &str, label: &str, hint: &str, value: bool, disabled: bool) -> String {
    let mut input = Input::new(OBJECT, name, Kind::Boolean, "with_label");
    input.label = Some(label.to_owned());
    input.hint = (!hint.is_empty()).then(|| escape_once_html(hint));
    input.checked = value;
    input.disabled = disabled;
    simple_form::render(&input)
}

fn integer(
    name: &str,
    label: &str,
    hint: &str,
    value: Option<i32>,
    disabled: bool,
    placeholder: Option<&str>,
    errors: &[String],
) -> String {
    let mut input = Input::new(OBJECT, name, Kind::Integer, "with_label");
    input.label = Some(label.to_owned());
    input.hint = (!hint.is_empty()).then(|| escape_once_html(hint));
    input.value = value.map(|value| value.to_string());
    input.disabled = disabled;
    input
        .input_html
        .push(("min".to_owned(), AttrValue::str("1")));
    if let Some(placeholder) = placeholder {
        input
            .input_html
            .push(("placeholder".to_owned(), AttrValue::str(placeholder)));
    }
    input.errors = errors.to_vec();
    simple_form::render(&input)
}

pub fn render(view: &Show<'_>) -> String {
    let policy = view.policy;
    let disabled = !policy.enabled;
    let age_options = crate::models::account_statuses_cleanup_policy::ALLOWED_MIN_STATUS_AGE
        .iter()
        .map(|value| {
            (
                t(view.locale, &format!("statuses_cleanup.min_age.{value}")).to_owned(),
                value.to_string(),
            )
        })
        .collect::<Vec<_>>();
    let mut age = Input::new(OBJECT, "min_status_age", Kind::Select, "with_label");
    age.label = Some(t(view.locale, "statuses_cleanup.min_age_label").to_owned());
    age.collection = age_options;
    age.value = Some(policy.min_status_age.to_string());
    age.disabled = disabled;
    age.errors = view.min_status_age_errors.to_vec();
    let row = |left: String, right: String| {
        format!(
            "<div class=\"fields-row\">\n<div class=\"fields-row__column fields-row__column-6 fields-group\">\n{left}\n</div>\n<div class=\"fields-row__column fields-row__column-6 fields-group\">\n{right}\n</div>\n</div>\n"
        )
    };
    let body = format!(
        "<div class=\"fields-row\">\n<div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n<div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n</div>\n<div class=\"flash-message\">{}</div>\n<h2>{}</h2>\n{}{}{}<h2>{}</h2>\n{}<div class=\"flash-message\">{}</div>\n",
        boolean(
            "enabled",
            t(view.locale, "statuses_cleanup.enabled"),
            t(view.locale, "statuses_cleanup.enabled_hint"),
            policy.enabled,
            false
        ),
        simple_form::render(&age),
        escape_once_html(t(view.locale, "statuses_cleanup.explanation")),
        escape_once_html(t(view.locale, "statuses_cleanup.exceptions")),
        row(
            boolean(
                "keep_pinned",
                t(view.locale, "statuses_cleanup.keep_pinned"),
                t(view.locale, "statuses_cleanup.keep_pinned_hint"),
                policy.keep_pinned,
                disabled
            ),
            boolean(
                "keep_direct",
                t(view.locale, "statuses_cleanup.keep_direct"),
                t(view.locale, "statuses_cleanup.keep_direct_hint"),
                policy.keep_direct,
                disabled
            )
        ),
        row(
            boolean(
                "keep_self_fav",
                t(view.locale, "statuses_cleanup.keep_self_fav"),
                t(view.locale, "statuses_cleanup.keep_self_fav_hint"),
                policy.keep_self_fav,
                disabled
            ),
            boolean(
                "keep_self_bookmark",
                t(view.locale, "statuses_cleanup.keep_self_bookmark"),
                t(view.locale, "statuses_cleanup.keep_self_bookmark_hint"),
                policy.keep_self_bookmark,
                disabled
            )
        ),
        row(
            boolean(
                "keep_polls",
                t(view.locale, "statuses_cleanup.keep_polls"),
                t(view.locale, "statuses_cleanup.keep_polls_hint"),
                policy.keep_polls,
                disabled
            ),
            boolean(
                "keep_media",
                t(view.locale, "statuses_cleanup.keep_media"),
                t(view.locale, "statuses_cleanup.keep_media_hint"),
                policy.keep_media,
                disabled
            )
        ),
        escape_once_html(t(view.locale, "statuses_cleanup.interaction_exceptions")),
        row(
            integer(
                "min_favs",
                t(view.locale, "statuses_cleanup.min_favs"),
                t(view.locale, "statuses_cleanup.min_favs_hint"),
                policy.min_favs,
                disabled,
                Some(t(view.locale, "statuses_cleanup.ignore_favs")),
                view.min_favs_errors
            ),
            integer(
                "min_reblogs",
                t(view.locale, "statuses_cleanup.min_reblogs"),
                t(view.locale, "statuses_cleanup.min_reblogs_hint"),
                policy.min_reblogs,
                disabled,
                Some(t(view.locale, "statuses_cleanup.ignore_reblogs")),
                view.min_reblogs_errors
            )
        ),
        escape_once_html(t(
            view.locale,
            "statuses_cleanup.interaction_exceptions_explanation"
        )),
    );
    let form = simple_form::form_for(
        &Form {
            record: Record::KeylessModel(OBJECT),
            as_name: None,
            url: PATH,
            html: vec![
                (
                    "id".to_owned(),
                    crate::vendor::action_view::AttrValue::str("edit_policy"),
                ),
                (
                    "method".to_owned(),
                    crate::vendor::action_view::AttrValue::str("put"),
                ),
            ],
            authenticity_token: view.token,
        },
        &body,
    );
    form
}
