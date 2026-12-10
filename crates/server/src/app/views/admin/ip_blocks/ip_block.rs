use crate::app::views::admin::ip_blocks::BATCH_OBJECT_NAME;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::ruby_string::is_blank;
use crate::vendor::simple_form;

pub struct IpBlock<'a> {
    pub id: i64,
    pub cidr: &'a str,
    pub accounts_path: &'a str,
    pub comment: Option<&'a str>,
    pub severity_label: &'a str,
}

pub fn render(view: &IpBlock<'_>) -> String {
    let checkbox = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("checkbox")),
            ("value".to_owned(), AttrValue::Str(view.id.to_string())),
            (
                "name".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}[ip_block_ids][]")),
            ),
            (
                "id".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}_ip_block_ids_{}", view.id)),
            ),
        ],
    );

    let link = action_view::link_to(Some(&Content::text(view.cidr)), view.accounts_path, &[]);

    let comment = match view.comment.filter(|value| !is_blank(value)) {
        Some(comment) => format!("·\n{}\n", escape_once_html(comment)),
        None => String::new(),
    };

    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {checkbox}\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n<samp>{link}</samp>\n{comment}<br>\n{}\n\
         </div>\n</div>\n</div>\n",
        escape_once_html(view.severity_label)
    )
}

pub fn severity_label(locale: &str, severity: &str) -> String {
    simple_form::translate(locale, &format!("labels.ip_block.severities.{severity}"))
        .unwrap_or_default()
        .to_owned()
}
