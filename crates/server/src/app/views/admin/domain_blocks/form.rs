use crate::app::views::admin::domain_blocks::{OBJECT_NAME, SEVERITIES};
use crate::app::views::views_i18n::t;
use crate::vendor::simple_form::{self, Input, Kind};

pub struct Fields<'a> {
    pub locale: &'a str,
    pub persisted: bool,
    pub domain: Option<&'a str>,
    pub severity: &'a str,
    pub reject_media: bool,
    pub reject_reports: bool,
    pub obfuscate: bool,
    pub private_comment: Option<&'a str>,
    pub public_comment: Option<&'a str>,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

fn boolean(view: &Fields<'_>, attribute: &str, checked: bool) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Boolean, "with_label");
    input.label = Some(t(view.locale, &format!("admin.domain_blocks.{attribute}")).to_owned());
    input.hint = Some(
        t(
            view.locale,
            &format!("admin.domain_blocks.{attribute}_hint"),
        )
        .to_owned(),
    );
    input.checked = checked;
    input.errors = (view.errors)(attribute);
    input
}

fn comment(view: &Fields<'_>, attribute: &str, value: Option<&str>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::String, "with_label");
    input.label = Some(t(view.locale, &format!("admin.domain_blocks.{attribute}")).to_owned());
    input.hint = Some(
        t(
            view.locale,
            &format!("admin.domain_blocks.{attribute}_hint"),
        )
        .to_owned(),
    );
    input.value = value.map(str::to_owned);
    input.errors = (view.errors)(attribute);
    input
}

pub fn render(view: &Fields<'_>) -> String {
    let mut domain = Input::new(OBJECT_NAME, "domain", Kind::String, "with_label");
    domain.label = Some(t(view.locale, "admin.domain_blocks.domain").to_owned());
    domain.hint = Some(t(view.locale, "admin.domain_blocks.new.hint").to_owned());
    domain.required = true;
    domain.disabled = view.persisted;
    domain.readonly = view.persisted;
    domain.value = view.domain.map(str::to_owned);
    domain.errors = (view.errors)("domain");

    let mut severity = Input::new(OBJECT_NAME, "severity", Kind::Select, "with_label");
    severity.label = Some(simple_form::label_translation(
        view.locale,
        &[OBJECT_NAME],
        None,
        "severity",
        &simple_form::humanize("severity"),
    ));
    severity.hint = Some(t(view.locale, "admin.domain_blocks.new.severity.desc_html").to_owned());
    severity.collection = SEVERITIES
        .iter()
        .map(|value| {
            (
                t(
                    view.locale,
                    &format!("admin.domain_blocks.new.severity.{value}"),
                )
                .to_owned(),
                (*value).to_owned(),
            )
        })
        .collect();
    severity.value = Some(view.severity.to_owned());
    severity.errors = (view.errors)("severity");

    format!(
        "<div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"field-group\">\n{}\n</div>\n\
         <div class=\"field-group\">\n{}\n</div>\n",
        simple_form::render(&domain),
        simple_form::render(&severity),
        simple_form::render(&boolean(view, "reject_media", view.reject_media)),
        simple_form::render(&boolean(view, "reject_reports", view.reject_reports)),
        simple_form::render(&boolean(view, "obfuscate", view.obfuscate)),
        simple_form::render(&comment(view, "private_comment", view.private_comment)),
        simple_form::render(&comment(view, "public_comment", view.public_comment)),
    )
}
