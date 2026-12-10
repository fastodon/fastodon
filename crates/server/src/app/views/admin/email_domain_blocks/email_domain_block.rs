use crate::app::views::admin::email_domain_blocks::BATCH_OBJECT_NAME;
use crate::app::views::views_i18n::{t, t_count};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct EmailDomainBlock<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub domain: &'a str,
    pub accounts_path: &'a str,
    pub parent_domain: Option<&'a str>,
    pub attempts: i64,
    pub allow_with_approval: bool,
}

pub fn render(view: &EmailDomainBlock<'_>) -> String {
    let checkbox = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("checkbox")),
            ("value".to_owned(), AttrValue::Str(view.id.to_string())),
            (
                "name".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}[email_domain_block_ids][]")),
            ),
            (
                "id".to_owned(),
                AttrValue::Str(format!(
                    "{BATCH_OBJECT_NAME}_email_domain_block_ids_{}",
                    view.id
                )),
            ),
        ],
    );

    let link = action_view::link_to(Some(&Content::text(view.domain)), view.accounts_path, &[]);

    let resolved = match view.parent_domain {
        Some(domain) => {
            let samp = action_view::content_tag("samp", Some(&Content::text(domain)), &[]);
            format!(
                "{}\n·\n",
                crate::app::views::views_i18n::t_with(
                    view.locale,
                    "admin.email_domain_blocks.resolved_through_html",
                    &[("domain", &samp)],
                )
            )
        }
        None => String::new(),
    };

    let attempts = escape_once_html(&t_count(
        view.locale,
        "admin.email_domain_blocks.attempts_over_week",
        view.attempts,
    ));

    let approval = if view.allow_with_approval {
        format!(
            "·\n{}\n",
            escape_once_html(t(
                view.locale,
                "admin.email_domain_blocks.allow_registrations_with_approval"
            ))
        )
    } else {
        String::new()
    };

    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {checkbox}\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n<samp>{link}</samp>\n<br>\n\
         {resolved}{attempts}\n{approval}</div>\n</div>\n</div>\n"
    )
}
