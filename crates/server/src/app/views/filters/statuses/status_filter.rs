use crate::app::helpers::application_helper::material_symbol;
use crate::app::helpers::statuses_helper::visibility_icon;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::models::status::Visibility;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_datetime::localized_datetime;
use crate::vendor::ruby_string::is_blank;

pub const OBJECT_NAME: &str = "form_status_filter_batch_action";

pub struct Media<'a> {
    pub description: &'a str,
    pub file_name: &'a str,
}

pub struct StatusFilter<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub spoiler_text: &'a str,
    pub content: &'a str,
    pub media: &'a [Media<'a>],
    pub account_url: &'a str,
    pub account_acct: &'a str,
    pub avatar_url: &'a str,
    pub status_url: &'a str,
    pub created_at: chrono::NaiveDateTime,
    pub edited_at: Option<chrono::NaiveDateTime>,
    pub visibility: Visibility,
    pub sensitive: bool,
    pub assets: &'a Assets,
}

fn stamp(locale: &str, at: chrono::NaiveDateTime, class: &str) -> String {
    let formatted = localized_datetime(at, locale);
    format!(
        "<time class=\"{class}\" datetime=\"{}\" title=\"{}\">{}</time>",
        crate::vendor::ruby_datetime::naive_time_iso8601(at),
        escape_once_html(&formatted),
        escape_once_html(&formatted)
    )
}

fn edited_stamp(locale: &str, at: chrono::NaiveDateTime, class: &str) -> String {
    let formatted = localized_datetime(at, locale);
    format!(
        "<time datetime=\"{}\" title=\"{}\" class=\"{class}\">{}</time>",
        crate::vendor::ruby_datetime::naive_time_iso8601(at),
        escape_once_html(&formatted),
        escape_once_html(&formatted)
    )
}

pub fn render(view: &StatusFilter<'_>) -> String {
    let content = if is_blank(view.spoiler_text) {
        view.content.to_owned()
    } else {
        format!(
            "<details><summary><strong>Content warning: {}</strong></summary>{}</details>",
            escape_once_html(view.spoiler_text),
            view.content
        )
    };

    let media: String = view
        .media
        .iter()
        .map(|media| {
            format!(
                "<abbr title=\"{}\">\n{}\n{}\n</abbr>\n",
                escape_once_html(media.description),
                material_symbol(view.assets, "link"),
                escape_once_html(media.file_name)
            )
        })
        .collect();

    let edited = view
        .edited_at
        .map(|at| {
            format!(
                "·\n{}\n",
                t_with(
                    view.locale,
                    "statuses.edited_at_html",
                    &[("date", &edited_stamp(view.locale, at, "formatted"))],
                )
            )
        })
        .unwrap_or_default();

    let sensitive = if view.sensitive {
        format!(
            "·\n{}\n{}\n",
            material_symbol(view.assets, "visibility_off"),
            escape_once_html(t(view.locale, "stream_entries.sensitive_content"))
        )
    } else {
        String::new()
    };

    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-checkbox\">\n\
         <input type=\"checkbox\" value=\"{}\" name=\"{OBJECT_NAME}[status_filter_ids][]\" id=\"{OBJECT_NAME}_status_filter_ids_{}\" />\n</label>\n\
         <div class=\"batch-table__row__content\"><div class=\"status__content\">{content}</div>{media}\
         <div class=\"detailed-status__meta\">\n\
         <a class=\"name-tag\" target=\"_blank\" rel=\"noopener\" href=\"{}\">\
         <img width=\"15\" height=\"15\" alt=\"\" class=\"avatar\" src=\"{}\" />\n\
         <div class=\"username\">{}</div>\n</a>·\n\
         <a class=\"detailed-status__datetime\" rel=\"noopener\" href=\"{}\">{}\n</a>{edited}·\n{}\n{}\n{sensitive}</div>\n</div>\n</div>\n",
        view.id,
        view.id,
        escape_once_html(view.account_url),
        escape_once_html(view.avatar_url),
        escape_once_html(view.account_acct),
        escape_once_html(view.status_url),
        stamp(view.locale, view.created_at, "formatted"),
        visibility_icon(view.visibility)
            .map(|icon| material_symbol(view.assets, icon))
            .unwrap_or_default(),
        escape_once_html(t(
            view.locale,
            &format!("statuses.visibilities.{}", view.visibility.name())
        ))
    )
}
