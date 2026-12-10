use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::export_domain_blocks::{ASSOCIATION, BATCH_OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue};
use crate::vendor::ruby_string::is_blank;
use crate::vendor::simple_form;

pub struct DomainBlock<'a> {
    pub locale: &'a str,
    pub index: usize,
    pub domain: &'a str,
    pub severity: &'a str,
    pub reject_media: bool,
    pub reject_reports: bool,
    pub obfuscate: bool,
    pub private_comment: Option<&'a str>,
    pub public_comment: Option<&'a str>,
    pub policies: &'a str,
    pub existing_relationships: bool,
    pub assets: &'a Assets,
}

pub fn object_name(index: usize) -> String {
    format!("{BATCH_OBJECT_NAME}[{ASSOCIATION}_attributes][{index}]")
}

fn hidden_field(object_name: &str, attribute: &str, value: Option<&str>) -> String {
    let mut attributes = vec![("type".to_owned(), AttrValue::str("hidden"))];
    if let Some(value) = value {
        attributes.push(("value".to_owned(), AttrValue::str(value)));
    }
    attributes.push((
        "name".to_owned(),
        AttrValue::Str(format!("{object_name}[{attribute}]")),
    ));
    attributes.push((
        "id".to_owned(),
        AttrValue::Str(format!(
            "{}_{attribute}",
            simple_form::sanitized_object_name(object_name)
        )),
    ));
    format!("{}\n", action_view::self_closing("input", &attributes))
}

pub fn render(view: &DomainBlock<'_>) -> String {
    let object_name = object_name(view.index);
    let sanitized = simple_form::sanitized_object_name(&object_name);

    let enabled_hidden = action_view::self_closing(
        "input",
        &[
            (
                "name".to_owned(),
                AttrValue::Str(format!("{object_name}[enabled]")),
            ),
            ("type".to_owned(), AttrValue::str("hidden")),
            ("value".to_owned(), AttrValue::str("0")),
        ],
    );
    let mut checkbox_attributes = vec![
        ("type".to_owned(), AttrValue::str("checkbox")),
        ("value".to_owned(), AttrValue::str("1")),
    ];
    if !view.existing_relationships {
        checkbox_attributes.push(("checked".to_owned(), AttrValue::str("checked")));
    }
    checkbox_attributes.push((
        "name".to_owned(),
        AttrValue::Str(format!("{object_name}[enabled]")),
    ));
    checkbox_attributes.push((
        "id".to_owned(),
        AttrValue::Str(format!("{sanitized}_enabled")),
    ));
    let checkbox = action_view::self_closing("input", &checkbox_attributes);

    let boolean = |flag: bool| if flag { "true" } else { "false" };
    let hidden = format!(
        "{}{}{}{}{}{}{}",
        hidden_field(&object_name, "domain", Some(view.domain)),
        hidden_field(&object_name, "severity", Some(view.severity)),
        hidden_field(
            &object_name,
            "reject_media",
            Some(boolean(view.reject_media))
        ),
        hidden_field(
            &object_name,
            "reject_reports",
            Some(boolean(view.reject_reports))
        ),
        hidden_field(&object_name, "obfuscate", Some(boolean(view.obfuscate))),
        hidden_field(&object_name, "private_comment", view.private_comment),
        hidden_field(&object_name, "public_comment", view.public_comment),
    );

    let comment = match view.public_comment.filter(|value| !is_blank(value)) {
        Some(comment) => format!("·\n{}\n", escape_once_html(comment)),
        None => String::new(),
    };

    let warning = if view.existing_relationships {
        format!(
            "·\n{}\n{}\n",
            material_symbol(view.assets, "warning"),
            escape_once_html(t(
                view.locale,
                "admin.export_domain_blocks.import.existing_relationships_warning"
            ))
        )
    } else {
        String::new()
    };

    let row_class = if view.existing_relationships {
        "batch-table__row batch-table__row--attention"
    } else {
        "batch-table__row"
    };

    format!(
        "<div class=\"{row_class}\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {enabled_hidden}{checkbox}\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n<strong>\n{}\n</strong>\n{hidden}<br>\n\
         {}\n{comment}{warning}</div>\n</div>\n</div>\n",
        escape_once_html(view.domain),
        view.policies
    )
}
