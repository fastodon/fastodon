use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::statuses::index::token_field;
use crate::app::views::admin::statuses::BATCH_OBJECT_NAME;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const TITLE_KEY: &str = "admin.statuses.status_title";

pub enum Trend<'a> {
    Allowed { score: &'a str, rank: i64 },
    PendingReview,
    NotAllowed,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub account_link: &'a str,
    pub reply_link: Option<&'a str>,
    pub application_name: &'a str,
    pub language_name: &'a str,
    pub visibility_name: &'a str,
    pub trend: Option<Trend<'a>>,
    pub reblogs_count: &'a str,
    pub quotes_count: &'a str,
    pub favourites_count: &'a str,
    pub status: &'a str,
    pub edits: &'a str,
    pub has_edits: bool,
}

pub struct HeadingActions<'a> {
    pub locale: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub status_id: i64,
    pub assets: &'a Assets,
    pub public_url: &'a str,
}

pub fn page_title(locale: &str, name: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, TITLE_KEY, &[("name", name)]))
    )
}

pub fn heading_actions(view: &HeadingActions<'_>) -> String {
    format!(
        "<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{}\
         <input multiple=\"multiple\" value=\"{}\" type=\"hidden\" name=\"{BATCH_OBJECT_NAME}[status_ids][]\" \
         id=\"{BATCH_OBJECT_NAME}_status_ids\" />\n\
         <button name=\"report\" type=\"submit\" class=\"button\" data-confirm=\"{}\">{}{}</button>\n</form>\
         <a class=\"button\" target=\"_blank\" rel=\"noopener\" href=\"{}\">{}</a>\n",
        escape_once_html(view.batch_path),
        token_field(view.authenticity_token),
        view.status_id,
        escape_once_html(t(view.locale, "admin.reports.are_you_sure")),
        material_symbol(view.assets, "flag"),
        escape_once_html(t(view.locale, "admin.statuses.batch.report")),
        escape_once_html(view.public_url),
        escape_once_html(t(view.locale, "admin.statuses.open")),
    )
}

fn row(label: &str, value: &str) -> String {
    format!(
        "<tr>\n<th>{}</th>\n<td>{value}</td>\n</tr>\n",
        escape_once_html(label)
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut rows = row(t(view.locale, "admin.statuses.account"), view.account_link);

    if let Some(link) = view.reply_link {
        rows.push_str(&row(t(view.locale, "admin.statuses.in_reply_to"), link));
    }

    rows.push_str(&row(
        t(view.locale, "admin.statuses.application"),
        &escape_once_html(view.application_name),
    ));
    rows.push_str(&row(
        t(view.locale, "admin.statuses.language"),
        &escape_once_html(view.language_name),
    ));
    rows.push_str(&row(
        t(view.locale, "admin.statuses.visibility"),
        &escape_once_html(view.visibility_name),
    ));

    if let Some(trend) = &view.trend {
        let value = match trend {
            Trend::Allowed { score, rank } => format!(
                "<abbr title=\"{}\">{}</abbr>",
                escape_once_html(&t_with(
                    view.locale,
                    "admin.trends.tags.current_score",
                    &[("score", score)],
                )),
                escape_once_html(&t_with(
                    view.locale,
                    "admin.trends.tags.trending_rank",
                    &[("rank", &rank.to_string())],
                ))
            ),
            Trend::PendingReview => escape_once_html(t(view.locale, "admin.trends.pending_review")),
            Trend::NotAllowed => {
                escape_once_html(t(view.locale, "admin.trends.not_allowed_to_trend"))
            }
        };
        rows.push_str(&format!(
            "<tr>\n<th>{}</th>\n<td>\n{value}\n</td>\n</tr>\n",
            escape_once_html(t(view.locale, "admin.statuses.trending"))
        ));
    }

    rows.push_str(&row(
        t(view.locale, "admin.statuses.reblogs"),
        &escape_once_html(view.reblogs_count),
    ));
    rows.push_str(&row(
        t(view.locale, "admin.statuses.quotes"),
        &escape_once_html(view.quotes_count),
    ));
    rows.push_str(&row(
        t(view.locale, "admin.statuses.favourites"),
        &escape_once_html(view.favourites_count),
    ));

    let history = if view.has_edits {
        format!("<ol class=\"history\">\n{}\n</ol>\n", view.edits)
    } else {
        format!(
            "<p>{}</p>\n",
            escape_once_html(t(view.locale, "admin.statuses.no_history"))
        )
    };

    format!(
        "<h3>{}</h3>\n<div class=\"table-wrapper\">\n<table class=\"table horizontal-table\">\n\
         <tbody>\n{rows}</tbody>\n</table>\n</div>\n<hr class=\"spacer\">\n<h3>{}</h3>\n{}\n\
         <hr class=\"spacer\">\n<h3 id=\"history\">{}</h3>\n{history}",
        escape_once_html(t(view.locale, "admin.statuses.metadata")),
        escape_once_html(t(view.locale, "admin.statuses.contents")),
        view.status,
        escape_once_html(t(view.locale, "admin.statuses.history")),
    )
}
