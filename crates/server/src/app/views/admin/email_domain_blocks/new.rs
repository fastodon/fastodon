use crate::app::views::admin::email_domain_blocks::{DOM_CLASS, OBJECT_NAME};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub domain: Option<&'a str>,
    pub allow_with_approval: bool,
    pub domain_errors: &'a [String],
    pub error_messages: &'a str,
    pub resolved_records: Option<&'a [String]>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.email_domain_blocks.new.title")
}

fn resolved_row(locale: &str, record: &str) -> String {
    let id = simple_form::sanitized_object_name(&format!(
        "{OBJECT_NAME}_other_domains_{}",
        record.replace(['.', '-'], "_")
    ))
    .to_string();
    let field = action_view::self_closing(
        "input",
        &[
            ("checked_value".to_owned(), AttrValue::str(record)),
            ("class".to_owned(), AttrValue::str("boolean optional")),
            ("type".to_owned(), AttrValue::str("checkbox")),
            ("value".to_owned(), AttrValue::str(record)),
            (
                "name".to_owned(),
                AttrValue::Str(format!("{OBJECT_NAME}[other_domains][]")),
            ),
            ("id".to_owned(), AttrValue::Str(id)),
        ],
    );
    let boxed = action_view::tag(
        "label",
        Some(&Content::safe(field)),
        &[("class".to_owned(), AttrValue::str("checkbox"))],
    );

    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {boxed}\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n<samp>{}</samp>\n<br>\n{}\n</div>\n</div>\n</div>\n",
        escape_once_html(record),
        escape_once_html(t(locale, "admin.email_domain_blocks.dns.types.mx"))
    )
}

pub fn render(view: &New<'_>) -> String {
    let mut domain = Input::new(OBJECT_NAME, "domain", Kind::String, "with_block_label");
    domain.label = Some(t(view.locale, "admin.email_domain_blocks.domain").to_owned());
    domain.hint =
        simple_form::translate_from_namespace(view.locale, "hints", &[OBJECT_NAME], None, "domain")
            .map(str::to_owned);
    // `validates :domain, presence: true`; the column defaults to "".
    domain.required_class_only = true;
    domain.value = Some(view.domain.unwrap_or_default().to_owned());
    domain.errors = view.domain_errors.to_vec();
    if view.resolved_records.is_some() {
        domain.input_html = vec![("readonly".to_owned(), AttrValue::Boolean(true))];
    }

    let mut allow = Input::new(
        OBJECT_NAME,
        "allow_with_approval",
        Kind::Boolean,
        "with_label",
    );
    allow.label = Some(
        t(
            view.locale,
            "admin.email_domain_blocks.allow_registrations_with_approval",
        )
        .to_owned(),
    );
    allow.checked = view.allow_with_approval;

    let resolved = match view.resolved_records {
        Some(records) if !records.is_empty() => {
            let rows: String = records
                .iter()
                .map(|record| resolved_row(view.locale, record))
                .collect();
            format!(
                "<p class=\"hint\">{}</p>\n<div class=\"batch-table\">\n\
                 <div class=\"batch-table__toolbar\">\n\
                 <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
                 <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
                 </label>\n<div class=\"batch-table__toolbar__actions\"></div>\n</div>\n\
                 <div class=\"batch-table__body\">\n{rows}</div>\n</div>\n<hr class=\"spacer\">\n",
                t(
                    view.locale,
                    "admin.email_domain_blocks.resolved_dns_records_hint_html"
                )
            )
        }
        _ => String::new(),
    };

    let button = if view.resolved_records.is_some() {
        simple_form::button(
            "save",
            t(view.locale, "admin.email_domain_blocks.new.create"),
            "submit",
        )
    } else {
        simple_form::button(
            "resolve",
            t(view.locale, "admin.email_domain_blocks.new.resolve"),
            "submit",
        )
    };

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         {resolved}<div class=\"actions\">\n{button}\n</div>\n",
        view.error_messages,
        simple_form::render(&domain),
        simple_form::render(&allow)
    );

    simple_form::form_for(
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
    )
}
