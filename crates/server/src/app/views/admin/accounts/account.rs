use crate::app::views::admin::accounts::BATCH_OBJECT_NAME;
use crate::app::views::admin::trends::checkbox;
use crate::app::views::views_i18n::{t, t_count};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_string::is_blank;

pub struct Account<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub selectable: bool,
    pub unavailable: bool,
    pub user_pending: bool,
    pub user_unconfirmed: bool,
    pub local: bool,
    pub account_link: &'a str,
    pub statuses_count: i64,
    pub followers_count: i64,
    pub timestamp: &'a str,
    pub email_link: Option<&'a str>,
    pub ip: &'a str,
    pub invite_request_text: Option<&'a str>,
    pub friendly_statuses_count: &'a str,
    pub friendly_followers_count: &'a str,
}

pub fn row_classes(unavailable: bool, user_pending: bool, user_unconfirmed: bool) -> String {
    let mut classes = String::new();
    if !unavailable && user_pending {
        classes.push_str(" batch-table__row--attention");
    }
    if unavailable || user_unconfirmed {
        classes.push_str(" batch-table__row--muted");
    }
    classes
}

pub fn render(view: &Account<'_>) -> String {
    let select = if view.selectable {
        format!(
            "{}\n",
            checkbox(&format!("{BATCH_OBJECT_NAME}[account_ids][]"), view.id)
        )
    } else {
        String::new()
    };

    let hidden = view.unavailable || view.user_pending;
    let count = |hidden: bool, friendly: &str, key: &str, count: i64| {
        format!(
            "<td class=\"accounts-table__count optional\">\n{}\n<small>{}</small>\n</td>\n",
            if hidden {
                "-".to_owned()
            } else {
                escape_once_html(friendly)
            },
            escape_once_html(&t_count(view.locale, key, count)),
        )
    };

    let extra = if view.local {
        format!(
            "{}\n<br>\n<samp class=\"ellipsized-ip\">{}</samp>\n",
            view.email_link.unwrap_or("-"),
            escape_once_html(view.ip)
        )
    } else {
        String::new()
    };

    let quote = match view
        .invite_request_text
        .filter(|_| !view.unavailable && view.user_pending)
        .filter(|text| !is_blank(text))
    {
        Some(text) => format!(
            "<div class=\"batch-table__row__content__quote\">\n<p>{}</p>\n</div>\n",
            escape_once_html(text)
        ),
        None => String::new(),
    };

    format!(
        "<div class=\"batch-table__row{}\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {select}</label>\n\
         <div class=\"batch-table__row__content batch-table__row__content--unpadded\">\n\
         <table class=\"accounts-table\">\n<tbody>\n<tr>\n<td>\n{}\n</td>\n{}{}\
         <td class=\"accounts-table__count\">\n{}\n<small>{}</small>\n</td>\n\
         <td class=\"accounts-table__extra\">\n{extra}</td>\n</tr>\n</tbody>\n</table>\n\
         {quote}</div>\n</div>\n",
        row_classes(view.unavailable, view.user_pending, view.user_unconfirmed),
        view.account_link,
        count(
            hidden,
            view.friendly_statuses_count,
            "accounts.posts",
            view.statuses_count
        ),
        count(
            hidden,
            view.friendly_followers_count,
            "accounts.followers",
            view.followers_count
        ),
        view.timestamp,
        escape_once_html(t(view.locale, "accounts.last_active")),
    )
}
