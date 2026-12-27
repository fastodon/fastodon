use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Input, Kind};

pub const OBJECT_NAME: &str = "doorkeeper_application";

pub const DOM_CLASS: &str = "doorkeeper_application";

pub struct Form<'a> {
    pub locale: &'a str,
    pub name: Option<&'a str>,
    pub website: Option<&'a str>,
    pub redirect_uri: Option<&'a str>,
    pub native_redirect_uri: &'a str,
    pub scope_groups: &'a [Vec<String>],
    pub selected_scopes: &'a [String],
    pub name_errors: &'a [String],
    pub redirect_uri_errors: &'a [String],
    pub scopes_errors: &'a [String],
}

fn attribute_label(locale: &str, attribute: &str) -> Option<String> {
    let translated = t(
        locale,
        &format!("activerecord.attributes.doorkeeper/application.{attribute}"),
    );
    (!translated.is_empty()).then(|| translated.to_owned())
}

/// `t("doorkeeper.scopes.#{scope}")` as HTML: a scope without a description (the v5
/// collection scopes) renders ActionView's missing-translation span.
pub fn scope_description(locale: &str, scope: &str) -> String {
    crate::app::views::views_i18n::translate(locale, &format!("doorkeeper.scopes.{scope}"))
        .expect("a scope key has segments")
}

pub fn scope_label(locale: &str, scope: &str) -> String {
    let classes = if crate::models::session_activation::DEFAULT_SCOPES
        .split(' ')
        .any(|default| default == scope)
    {
        "scope-danger"
    } else {
        ""
    };
    action_view::safe_join(
        &[
            Content::safe(action_view::tag(
                "samp",
                Some(&Content::text(scope)),
                &[("class".to_owned(), AttrValue::str(classes))],
            )),
            Content::safe(action_view::tag(
                "span",
                Some(&Content::safe(scope_description(locale, scope))),
                &[("class".to_owned(), AttrValue::str("hint"))],
            )),
        ],
        "",
    )
}

pub fn render(view: &Form<'_>) -> String {
    // `validates :name, presence: true` marks it required, without the HTML attribute.
    let mut name = Input::new(OBJECT_NAME, "name", Kind::String, "with_label");
    name.label = attribute_label(view.locale, "name");
    name.required_class_only = true;
    name.value = view.name.map(str::to_owned);
    name.errors = view.name_errors.to_vec();

    let mut website = Input::new(OBJECT_NAME, "website", Kind::String, "with_label");
    website.label = attribute_label(view.locale, "website");
    website.value = view.website.map(str::to_owned);

    // A `text` column.
    let mut redirect = Input::new(OBJECT_NAME, "redirect_uri", Kind::Text, "with_block_label");
    redirect.label = attribute_label(view.locale, "redirect_uri");
    redirect.hint = Some(escape_once_html(t(
        view.locale,
        "doorkeeper.applications.help.redirect_uri",
    )));
    redirect.required = true;
    redirect.value = view.redirect_uri.map(str::to_owned);
    redirect.errors = view.redirect_uri_errors.to_vec();

    let scopes_label = action_view::tag(
        "label",
        Some(&Content::safe(format!(
            "{} <abbr title=\"required\">*</abbr>",
            escape_once_html(&attribute_label(view.locale, "scopes").unwrap_or_default())
        ))),
        &[
            ("class".to_owned(), AttrValue::str("string required")),
            (
                "for".to_owned(),
                AttrValue::Str(format!(
                    "{OBJECT_NAME}_{}",
                    attribute_label(view.locale, "scopes").unwrap_or_default()
                )),
            ),
        ],
    );

    let groups: String = view
        .scope_groups
        .iter()
        .map(|group| {
            let mut input = Input::new(OBJECT_NAME, "scopes", Kind::CheckBoxes, "with_block_label");
            input.show_label = false;
            input.collection = group
                .iter()
                .map(|scope| (scope_label(view.locale, scope), scope.clone()))
                .collect();
            input.collection_html_labels = true;
            input.collection_wrapper_tag = Some("ul".to_owned());
            input.item_wrapper_tag = Some("li".to_owned());
            input.selected = view.selected_scopes.to_vec();
            input.emit_selected_attribute = true;
            input.errors = view.scopes_errors.to_vec();
            format!("{}\n", simple_form::render(&input))
        })
        .collect();

    format!(
        "<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n<p class=\"hint\">{}</p>\n</div>\n\
         <div class=\"field-group\">\n<div class=\"input with_block_label\">\n{scopes_label}\n\
         <span class=\"hint\">{}</span>\n</div>\n{groups}</div>\n",
        simple_form::render(&name),
        simple_form::render(&website),
        simple_form::render(&redirect),
        t_with(
            view.locale,
            "doorkeeper.applications.help.native_redirect_uri",
            &[(
                "native_redirect_uri",
                &action_view::tag("code", Some(&Content::text(view.native_redirect_uri)), &[],)
            )],
        ),
        escape_once_html(
            simple_form::translate(view.locale, "hints.defaults.scopes").unwrap_or_default()
        ),
    )
}
