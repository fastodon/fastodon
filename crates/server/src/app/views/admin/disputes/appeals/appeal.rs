use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Approved,
    Rejected,
    Pending,
}

pub struct Appeal<'a> {
    pub locale: &'a str,
    pub strike_path: &'a str,
    pub avatar_url: &'a str,
    pub action_label: &'a str,
    pub created_at_iso: &'a str,
    pub created_at: &'a str,
    pub has_report: bool,
    pub status: Status,
}

pub fn render(view: &Appeal<'_>) -> String {
    let report = if view.has_report {
        format!(
            "·\n{}\n",
            escape_once_html(t(view.locale, "admin.reports.title"))
        )
    } else {
        String::new()
    };

    let (class, key) = match view.status {
        Status::Approved => ("information-badge accept", "admin.strikes.appeal_approved"),
        Status::Rejected => ("information-badge reject", "admin.strikes.appeal_rejected"),
        Status::Pending => ("information-badge limit", "admin.strikes.appeal_pending"),
    };
    let badge = action_view::content_tag(
        "span",
        Some(&Content::text(t(view.locale, key))),
        &[("class".to_owned(), AttrValue::str(class))],
    );

    let body = format!(
        "<div class=\"log-entry__header admin-row-with-status\">\n<div class=\"log-entry__avatar\">\n\
         <img alt=\"\" width=\"40\" height=\"40\" class=\"avatar\" src=\"{}\" />\n</div>\n\
         <div class=\"log-entry__content admin-row-with-status__content\">\n\
         <div class=\"log-entry__title\">\n{}\n</div>\n\
         <div class=\"log-entry__timestamp\">\n\
         <time class=\"formatted\" datetime=\"{}\">\n{}\n</time>\n{report}\
         </div>\n</div>\n{badge}\n</div>\n",
        escape_once_html(view.avatar_url),
        view.action_label,
        escape_once_html(view.created_at_iso),
        escape_once_html(view.created_at)
    );

    let class = if view.status == Status::Approved {
        "log-entry log-entry--inactive"
    } else {
        "log-entry"
    };

    action_view::link_to(
        Some(&Content::safe(body)),
        view.strike_path,
        &[("class".to_owned(), AttrValue::str(class))],
    )
}
