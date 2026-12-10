use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::reports::FILTER_KEYS;
use crate::app::views::views_i18n::{t, t_count, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const TITLE_KEY: &str = "admin.reports.title";

pub enum Limit {
    Suspended,
    Deleted,
    Silenced,
    Disabled,
    None,
}

pub struct Summary<'a> {
    pub reporter: super::header_details::Reporter<'a>,
    pub report_path: &'a str,
    pub comment: Option<&'a str>,
    pub status_count: i64,
    pub media_count: i64,
    pub collection_count: i64,
    pub forwarded_to: Option<&'a str>,
    pub assigned_link: Option<&'a str>,
}

pub struct Card<'a> {
    pub locale: &'a str,
    pub account_link: &'a str,
    pub account_path: &'a str,
    pub notes_count: i64,
    pub limit: Limit,
    pub summaries: &'a [Summary<'a>],
    pub assets: &'a Assets,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub status_links: &'a [String],
    pub origin_links: &'a [String],
    pub search_url: &'a str,
    pub carried: &'a [(String, String)],
    pub by_target_domain: Option<&'a str>,
    pub reset_path: &'a str,
    pub cards: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

fn icon(symbol: &str, title: &str, count: i64) -> String {
    format!(
        "<span class=\"report-card__summary__item__content__icon\" title=\"{}\">\n{symbol}\n{count}\n</span>\n",
        escape_once_html(title)
    )
}

pub fn card(view: &Card<'_>) -> String {
    let limit = match view.limit {
        Limit::Suspended => format!(
            "<span class=\"red\">{}</span>\n",
            escape_once_html(t(view.locale, "admin.accounts.suspended"))
        ),
        Limit::Deleted => format!(
            "<span class=\"red\">{}</span>\n",
            escape_once_html(t(view.locale, "admin.accounts.deleted"))
        ),
        Limit::Silenced => format!(
            "<span class=\"red\">{}</span>\n",
            escape_once_html(t(view.locale, "admin.accounts.silenced"))
        ),
        Limit::Disabled => format!(
            "<span class=\"red\">{}</span>\n",
            escape_once_html(t(view.locale, "admin.accounts.disabled"))
        ),
        Limit::None => format!(
            "<span class=\"neutral\">{}</span>\n",
            escape_once_html(t(view.locale, "admin.accounts.no_limits_imposed"))
        ),
    };

    let summaries: String = view
        .summaries
        .iter()
        .map(|summary| {
            let forwarded = summary
                .forwarded_to
                .map(|domain| {
                    format!(
                        "\u{b7}\n{}\n",
                        escape_once_html(&t_with(
                            view.locale,
                            "admin.reports.forwarded_to",
                            &[("domain", domain)],
                        ))
                    )
                })
                .unwrap_or_default();
            let comment = match summary.comment {
                Some(comment) => escape_once_html(comment),
                None => escape_once_html(t(view.locale, "admin.reports.comment.none")),
            };
            let assigned = match summary.assigned_link {
                Some(link) => format!("{link}\n"),
                None => "-\n".to_owned(),
            };
            format!(
                "<div class=\"report-card__summary__item\">\n\
                 <div class=\"report-card__summary__item__reported-by\">\n{}</div>\n\
                 <div class=\"report-card__summary__item__content\">\n<a href=\"{}\">\
                 <div class=\"one-line\">{comment}</div>\n{}{}{}{forwarded}</a></div>\n\
                 <div class=\"report-card__summary__item__assigned\">\n{assigned}</div>\n</div>\n",
                super::header_details::reporter_html(&summary.reporter),
                escape_once_html(summary.report_path),
                icon(
                    &material_symbol(view.assets, "comment"),
                    t(view.locale, "admin.accounts.statuses"),
                    summary.status_count
                ),
                icon(
                    &material_symbol(view.assets, "photo_camera"),
                    t(view.locale, "admin.accounts.media_attachments"),
                    summary.media_count
                ),
                icon(
                    &material_symbol(view.assets, "category"),
                    t(view.locale, "admin.accounts.collections"),
                    summary.collection_count
                ),
            )
        })
        .collect();

    format!(
        "<div class=\"report-card\">\n<div class=\"report-card__profile\">\n{}\n\
         <div class=\"report-card__profile__stats\">\n<a href=\"{}\">{}</a>\n<br>\n{limit}</div>\n</div>\n\
         <div class=\"report-card__summary\">\n{summaries}</div>\n</div>\n",
        view.account_link,
        escape_once_html(view.account_path),
        escape_once_html(&t_count(
            view.locale,
            "admin.reports.account.notes",
            view.notes_count
        )),
    )
}

fn hidden(name: &str, value: &str) -> String {
    format!(
        "{}\n",
        crate::vendor::action_view::builder_hidden_field(name, Some(value))
    )
}

pub fn render(view: &Index<'_>) -> String {
    let subset = |label: &str, links: &[String]| {
        let items: String = links
            .iter()
            .map(|link| format!("<li>{link}</li>\n"))
            .collect();
        format!(
            "<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{items}</ul>\n</div>\n",
            escape_once_html(label)
        )
    };

    let carried: String = FILTER_KEYS
        .iter()
        .map(|key| {
            match view
                .carried
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
            {
                Some(value) => hidden(key, value),
                None => "\n".to_owned(),
            }
        })
        .collect();

    let field_value = view
        .by_target_domain
        .map(|value| format!("value=\"{}\" ", escape_once_html(value)))
        .unwrap_or_default();

    format!(
        "<div class=\"filters\">\n{}{}</div>\n\
         <form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" method=\"get\">\
         <div class=\"fields-group\">\n{carried}\
         <div class=\"input string optional\">\n\
         <input {field_value}class=\"string optional\" placeholder=\"{}\" type=\"text\" \
         name=\"by_target_domain\" id=\"by_target_domain\" />\n</div>\n\
         <div class=\"actions\">\n<button class=\"button\">{}</button>\n\
         <a class=\"button button--dangerous\" href=\"{}\">{}</a>\n</div>\n</div>\n</form>{}{}\n",
        subset(t(view.locale, "admin.reports.status"), view.status_links),
        subset(
            t(view.locale, "admin.reports.target_origin"),
            view.origin_links
        ),
        escape_once_html(view.search_url),
        escape_once_html(t(view.locale, "admin.reports.by_target_domain")),
        escape_once_html(t(view.locale, "admin.accounts.search")),
        escape_once_html(view.reset_path),
        escape_once_html(t(view.locale, "admin.accounts.reset")),
        view.cards,
        view.pagination,
    )
}
