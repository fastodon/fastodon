use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Show<'a> {
    pub locale: &'a str,
    pub token: Option<&'a str>,
    pub page: i64,
    pub carried: &'a [(String, String)],
    pub relationship: &'a str,
    pub relationship_links: &'a [String],
    pub status_links: &'a [String],
    pub activity_links: &'a [String],
    pub order_links: &'a [String],
    pub actions: &'a str,
    pub accounts: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.relationships")
}

fn subset(label: &str, links: &[String]) -> String {
    let links = links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect::<String>();
    format!(
        "<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{links}</ul>\n</div>\n",
        escape_once_html(label)
    )
}

pub fn render(view: &Show<'_>) -> String {
    let token = view.token.map_or_else(String::new, |token| {
        format!(
            "<input type=\"hidden\" name=\"authenticity_token\" value=\"{}\" />",
            escape_once_html(token)
        )
    });
    let carried = view
        .carried
        .iter()
        .map(|(key, value)| {
            format!(
                "<input type=\"hidden\" name=\"{}\" id=\"{}\" value=\"{}\" />\n",
                escape_once_html(key),
                escape_once_html(key),
                escape_once_html(value)
            )
        })
        .collect::<String>();
    let body = if view.accounts.is_empty() {
        view.nothing_here.to_owned()
    } else {
        view.accounts.concat()
    };
    format!(
        "<div class=\"filters\">\n{}{}{}{}</div>\n\
         <form action=\"/relationships\" accept-charset=\"UTF-8\" method=\"post\">\
         <input type=\"hidden\" name=\"_method\" value=\"patch\" />\
         {token}<input type=\"hidden\" name=\"page\" id=\"page\" value=\"{}\" />\n\
         {carried}{}<div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n</label>\n\
         <div class=\"batch-table__toolbar__actions\">\n{}\n</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}\n</div>\n</div>\n</form>{}\n",
        subset(
            t(view.locale, "relationships.relationship"),
            view.relationship_links
        ),
        subset(t(view.locale, "relationships.status"), view.status_links),
        subset(
            t(view.locale, "relationships.activity"),
            view.activity_links
        ),
        subset(t(view.locale, "generic.order_by"), view.order_links),
        view.page,
        "\n".repeat(6usize.saturating_sub(view.carried.len())),
        view.actions,
        view.pagination,
    )
}

pub struct Row<'a> {
    pub locale: &'a str,
    pub assets: &'a Assets,
    pub account_id: i64,
    pub following: bool,
    pub followed_by: bool,
    pub account_link: &'a str,
    pub statuses_count: i64,
    pub statuses_display: &'a str,
    pub followers_count: i64,
    pub followers_display: &'a str,
    pub last_status_at: Option<(&'a str, &'a str)>,
}

pub fn row(view: &Row<'_>) -> String {
    let Row {
        locale,
        assets,
        account_id,
        following,
        followed_by,
        account_link,
        statuses_count,
        statuses_display,
        followers_count,
        followers_display,
        last_status_at,
    } = *view;
    let icon = crate::app::helpers::application_helper::interrelationships_icon(
        assets,
        following,
        followed_by,
        locale,
    )
    .map_or_else(String::new, |icon| format!("{icon}\n"));
    let last_active = last_status_at.map_or_else(
        || "-".to_owned(),
        |(datetime, label)| {
            format!(
                "<time class=\"time-ago\" datetime=\"{datetime}\" title=\"{label}\">{label}</time>"
            )
        },
    );
    format!(
        "<div class=\"batch-table__row\">\n<label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         <input type=\"checkbox\" value=\"{account_id}\" name=\"form_account_batch[account_ids][]\" id=\"form_account_batch_account_ids_{account_id}\" />\n\
         </label>\n<div class=\"batch-table__row__content batch-table__row__content--unpadded\">\n\
         <table class=\"accounts-table\">\n<tbody>\n<tr>\n<td class=\"accounts-table__interrelationships\">\n{icon}</td>\n\
         <td>{account_link}</td>\n<td class=\"accounts-table__count optional\">\n{}\n<small>{}</small>\n</td>\n\
         <td class=\"accounts-table__count optional\">\n{}\n<small>{}</small>\n</td>\n\
         <td class=\"accounts-table__count\">\n{last_active}\n<small>{}</small>\n</td>\n</tr>\n</tbody>\n</table>\n</div>\n</div>\n",
        escape_once_html(statuses_display),
        escape_once_html(&crate::app::views::views_i18n::t_count(
            locale,
            "accounts.posts",
            statuses_count
        )),
        escape_once_html(followers_display),
        escape_once_html(&crate::app::views::views_i18n::t_count(
            locale,
            "accounts.followers",
            followers_count
        )),
        escape_once_html(t(locale, "accounts.last_active")),
    )
}
