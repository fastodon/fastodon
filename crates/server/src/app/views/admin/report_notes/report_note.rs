use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct ReportNote<'a> {
    pub dom_id: &'a str,
    pub avatar_url: &'a str,
    pub account_username: &'a str,
    pub account_path: &'a str,
    pub created_at_iso8601: &'a str,
    pub created_at_title: &'a str,
    pub created_at_date: &'a str,
    pub content_html: &'a str,
    pub delete_link: &'a str,
}

/// The note's model; the partial renders all three, and `dom_id` names each by its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ReportNote,
    AccountModerationNote,
    InstanceModerationNote,
}

/// `dom_id(note)`.
pub fn dom_id(kind: Kind, id: i64) -> String {
    let prefix = match kind {
        Kind::ReportNote => "report_note",
        Kind::AccountModerationNote => "account_moderation_note",
        Kind::InstanceModerationNote => "instance_moderation_note",
    };
    format!("{prefix}_{id}")
}

pub fn render(view: &ReportNote<'_>) -> String {
    let avatar = format!(
        "{} />",
        action_view::void(
            "img",
            &[
                (
                    "class".to_owned(),
                    AttrValue::str("report-notes__item__avatar"),
                ),
                ("src".to_owned(), AttrValue::str(view.avatar_url)),
            ],
        )
        .trim_end_matches('>')
    );

    let username = action_view::link_to(
        Some(&Content::text(view.account_username)),
        view.account_path,
        &[],
    );

    let time = action_view::tag(
        "time",
        Some(&Content::safe(format!(
            "\n{}\n",
            escape_once_html(view.created_at_date)
        ))),
        &[
            ("class".to_owned(), AttrValue::str("relative-formatted")),
            (
                "datetime".to_owned(),
                AttrValue::str(view.created_at_iso8601),
            ),
            ("title".to_owned(), AttrValue::str(view.created_at_title)),
        ],
    );

    let timestamp = format!(
        "<a class=\"timestamp\" href=\"#{}\">\n{time}\n</a>\n",
        escape_once_html(view.dom_id)
    );

    let actions = if view.delete_link.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"report-notes__item__actions\">\n{}\n</div>\n",
            view.delete_link
        )
    };

    format!(
        "<div class=\"report-notes__item\" id=\"{}\">\n{avatar}\n\
         <div class=\"report-notes__item__header\">\n\
         <span class=\"username\">\n{username}\n</span>\n{timestamp}</div>\n\
         <div class=\"report-notes__item__content\">\n{}\n</div>\n{actions}</div>\n",
        escape_once_html(view.dom_id),
        view.content_html,
    )
}
