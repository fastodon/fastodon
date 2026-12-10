use chrono::NaiveDateTime;

use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Credential<'a> {
    pub nickname: &'a str,
    pub created_at: NaiveDateTime,
    pub delete_link: &'a str,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub credentials: &'a [Credential<'a>],
    pub new_path: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.webauthn_authentication")
}

pub fn render(view: &Index<'_>) -> String {
    let rows: String = view
        .credentials
        .iter()
        .map(|credential| {
            let date = crate::vendor::ruby_datetime::localized_with_month_name(
                credential.created_at.date(),
                view.locale,
            );
            let registered = t_with(
                view.locale,
                "webauthn_credentials.registered_on",
                &[("date", &date)],
            );
            format!(
                "<tr>\n<td>{}</td>\n<td>{}</td>\n<td>\n{}\n</td>\n</tr>\n",
                escape_once_html(credential.nickname),
                escape_once_html(&registered),
                credential.delete_link
            )
        })
        .collect();
    let add = action_view::link_to(
        Some(&Content::text(t(view.locale, "webauthn_credentials.add"))),
        view.new_path,
        &[("class".to_owned(), AttrValue::str("button button--block"))],
    );
    format!(
        "<div class=\"table-wrapper\">\n<table class=\"table\">\n<tbody>\n{rows}</tbody>\n</table>\n</div>\n<hr class=\"spacer\">\n<div class=\"simple_form\">\n{add}\n</div>\n"
    )
}
