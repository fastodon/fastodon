use crate::app::views::admin::username_blocks::BATCH_OBJECT_NAME;
use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct UsernameBlock<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub username: &'a str,
    pub exact: bool,
    pub allow_with_approval: bool,
    pub edit_path: &'a str,
}

pub fn render(view: &UsernameBlock<'_>) -> String {
    let checkbox = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("checkbox")),
            ("value".to_owned(), AttrValue::Str(view.id.to_string())),
            (
                "name".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}[username_block_ids][]")),
            ),
            (
                "id".to_owned(),
                AttrValue::Str(format!(
                    "{BATCH_OBJECT_NAME}_username_block_ids_{}",
                    view.id
                )),
            ),
        ],
    );

    let link = action_view::link_to(Some(&Content::text(view.username)), view.edit_path, &[]);
    let samp = action_view::content_tag("samp", Some(&Content::safe(link)), &[]);

    let key = if view.exact {
        "admin.username_blocks.matches_exactly_html"
    } else {
        "admin.username_blocks.contains_html"
    };
    let heading = t_with(view.locale, key, &[("string", &samp)]);

    let status = if view.allow_with_approval {
        t(
            view.locale,
            "admin.email_domain_blocks.allow_registrations_with_approval",
        )
    } else {
        t(view.locale, "admin.username_blocks.block_registrations")
    };

    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {checkbox}\n<div class=\"sr-only\">{}</div>\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n{heading}\n<br>\n{}\n</div>\n</div>\n</div>\n",
        escape_once_html(view.username),
        escape_once_html(status)
    )
}
