use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Input, Kind};

pub const OBJECT_NAME: &str = "custom_filter";

pub const VALID_CONTEXTS: [&str; 5] = ["home", "notifications", "public", "thread", "account"];

pub const EXPIRATION_DURATIONS: [i64; 6] = [1_800, 3_600, 21_600, 43_200, 86_400, 604_800];

pub const ACTIONS: [&str; 3] = ["warn", "blur", "hide"];

pub struct FilterFields<'a> {
    pub locale: &'a str,
    pub title: Option<&'a str>,
    pub expires_in: Option<i64>,
    pub context: &'a [String],
    pub filter_action: &'a str,
    pub has_statuses: bool,
    pub statuses_path: &'a str,
    pub keyword_rows: &'a str,
    pub add_keyword_link: &'a str,
    pub title_errors: &'a [String],
    pub context_errors: &'a [String],
}

fn action_label(locale: &str, action: &str) -> String {
    format!(
        "{}{}",
        escape_once_html(
            simple_form::translate(locale, &format!("labels.filters.actions.{action}"))
                .unwrap_or_default()
        ),
        action_view::tag(
            "span",
            Some(&action_view::Content::text(
                simple_form::translate(locale, &format!("hints.filters.actions.{action}"))
                    .unwrap_or_default()
            )),
            &[("class".to_owned(), AttrValue::str("hint"))],
        )
    )
}

pub fn render(view: &FilterFields<'_>) -> String {
    let mut title = Input::new(OBJECT_NAME, "title", Kind::String, "with_label");
    title.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["custom_filter"],
        None,
        "title",
    )
    .map(str::to_owned);
    title.required_class_only = true;
    title.value = view.title.map(str::to_owned);
    title.errors = view.title_errors.to_vec();

    let mut expires_in = Input::new(OBJECT_NAME, "expires_in", Kind::Select, "with_label");
    expires_in.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["custom_filter"],
        None,
        "expires_in",
    )
    .map(str::to_owned);
    expires_in.include_blank = true;
    expires_in.blank_label = Some(t(view.locale, "invites.expires_in_prompt").to_owned());
    expires_in.collection = EXPIRATION_DURATIONS
        .iter()
        .map(|seconds| {
            (
                t(view.locale, &format!("invites.expires_in.{seconds}")).to_owned(),
                seconds.to_string(),
            )
        })
        .collect();
    expires_in.value = view.expires_in.map(|value| value.to_string());

    let mut context = Input::new(OBJECT_NAME, "context", Kind::CheckBoxes, "with_block_label");
    context.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["custom_filter"],
        None,
        "context",
    )
    .map(str::to_owned);
    context.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &["custom_filter"],
        None,
        "context",
    )
    .map(str::to_owned);
    context.collection = VALID_CONTEXTS
        .iter()
        .map(|value| {
            (
                t(view.locale, &format!("filters.contexts.{value}")).to_owned(),
                (*value).to_owned(),
            )
        })
        .collect();
    context.collection_wrapper_tag = Some("ul".to_owned());
    context.item_wrapper_tag = Some("li".to_owned());
    context.selected = view.context.to_vec();
    context.errors = view.context_errors.to_vec();
    context.required_class_only = true;

    let mut action = Input::new(
        OBJECT_NAME,
        "filter_action",
        Kind::RadioButtons,
        "with_block_label",
    );
    action.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["custom_filter"],
        None,
        "filter_action",
    )
    .map(str::to_owned);
    action.hint = simple_form::translate(view.locale, "hints.filters.action").map(str::to_owned);
    action.required = true;
    action.collection = ACTIONS
        .iter()
        .map(|value| (action_label(view.locale, value), (*value).to_owned()))
        .collect();
    action.collection_html_labels = true;
    action.selected = vec![view.filter_action.to_owned()];

    let statuses = if view.has_statuses {
        format!(
            "<h2>{}</h2>\n<p class=\"muted-hint\">{}</p>\n<hr class=\"spacer\">\n",
            escape_once_html(t(view.locale, "filters.edit.statuses")),
            t_with(
                view.locale,
                "filters.edit.statuses_hint_html",
                &[("path", view.statuses_path)],
            )
        )
    } else {
        String::new()
    };

    format!(
        "<div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n<hr class=\"spacer\">\n\
         <div class=\"fields-group\">\n{}\n</div>\n<hr class=\"spacer\">\n{statuses}\
         <h2>{}</h2>\n<div class=\"table-wrapper\">\n<table class=\"table keywords-table\">\n\
         <thead>\n<tr>\n<th>{}</th>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n\
         <tbody>\n{}\n</tbody>\n<tfoot>\n<tr>\n<td colspan=\"3\">\n{}</td>\n</tr>\n</tfoot>\n</table>\n</div>\n",
        simple_form::render(&title),
        simple_form::render(&expires_in),
        simple_form::render(&context),
        simple_form::render(&action),
        escape_once_html(t(view.locale, "filters.edit.keywords")),
        escape_once_html(
            simple_form::translate(view.locale, "labels.defaults.phrase").unwrap_or_default()
        ),
        escape_once_html(
            simple_form::translate(view.locale, "labels.defaults.whole_word").unwrap_or_default()
        ),
        view.keyword_rows,
        view.add_keyword_link
    )
}
