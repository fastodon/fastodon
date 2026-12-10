use crate::app::views::admin::follow_recommendations::BATCH_OBJECT_NAME;
use crate::app::views::views_i18n::{t, t_count_or};
use crate::vendor::action_view::{self, escape_once_html, AttrValue};

pub struct Account<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub account_link: &'a str,
    pub statuses_count: i64,
    pub followers_count: i64,
    pub statuses_display: &'a str,
    pub followers_display: &'a str,
    pub last_status_at: Option<(&'a str, &'a str)>,
}

fn count_cell(value: &str, label: &str, extra: &str) -> String {
    format!(
        "<td class=\"accounts-table__count{extra}\">\n{}\n<small>{}</small>\n</td>\n",
        escape_once_html(value),
        escape_once_html(label)
    )
}

pub fn render(view: &Account<'_>) -> String {
    let checkbox = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("checkbox")),
            ("value".to_owned(), AttrValue::Str(view.id.to_string())),
            (
                "name".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}[account_ids][]")),
            ),
            (
                "id".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}_account_ids_{}", view.id)),
            ),
        ],
    );

    let last_active = match view.last_status_at {
        Some((iso, formatted)) => format!(
            "<time class=\"time-ago\" datetime=\"{}\" title=\"{}\">{}</time>\n",
            escape_once_html(iso),
            escape_once_html(formatted),
            escape_once_html(formatted)
        ),
        None => "-\n".to_owned(),
    };

    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {checkbox}\n</label>\n\
         <div class=\"batch-table__row__content batch-table__row__content--unpadded\">\n\
         <table class=\"accounts-table\">\n<tbody>\n<tr>\n<td>{}</td>\n{}{}\
         <td class=\"accounts-table__count\">\n{last_active}<small>{}</small>\n</td>\n\
         </tr>\n</tbody>\n</table>\n</div>\n</div>\n",
        view.account_link,
        count_cell(
            view.statuses_display,
            &t_count_or(view.locale, "accounts.posts", view.statuses_count),
            " optional"
        ),
        count_cell(
            view.followers_display,
            &t_count_or(view.locale, "accounts.followers", view.followers_count),
            " optional"
        ),
        escape_once_html(t(view.locale, "accounts.last_active"))
    )
}
