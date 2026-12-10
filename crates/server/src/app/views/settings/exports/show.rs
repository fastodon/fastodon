use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::number_helper;
use crate::vendor::ruby_datetime::localized_datetime;

pub struct Row<'a> {
    pub label_key: &'a str,
    pub value: String,
    pub link: &'a str,
}

pub struct BackupEntry<'a> {
    pub created_at: chrono::NaiveDateTime,
    pub size: Option<String>,
    pub download_link: &'a str,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub rows: &'a [Row<'a>],
    pub request_link: &'a str,
    pub backups: &'a [BackupEntry<'a>],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.export")
}

pub fn delimited(value: i64, locale: &str) -> String {
    number_helper::number_with_delimiter_for_locale(value, locale)
        .unwrap_or_else(|| value.to_string())
}

pub fn render(view: &Show<'_>) -> String {
    let rows: String = view
        .rows
        .iter()
        .map(|row| {
            format!(
                "<tr>\n<th>{}</th>\n<td>{}</td>\n<td>{}</td>\n</tr>\n",
                escape_once_html(t(view.locale, row.label_key)),
                escape_once_html(&row.value),
                row.link
            )
        })
        .collect();

    let request = if view.request_link.is_empty() {
        String::new()
    } else {
        format!("<p>{}</p>\n", view.request_link)
    };

    let backups = if view.backups.is_empty() {
        String::new()
    } else {
        let entries: String = view
            .backups
            .iter()
            .map(|backup| {
                let formatted = localized_datetime(backup.created_at, view.locale);
                let tail = match &backup.size {
                    Some(size) => format!(
                        "<td>{}</td>\n<td>{}</td>\n",
                        escape_once_html(size),
                        backup.download_link
                    ),
                    None => format!(
                        "<td colspan=\"2\">{}</td>\n",
                        escape_once_html(t(view.locale, "exports.archive_takeout.in_progress"))
                    ),
                };
                format!(
                    "<tr>\n<td>\n<time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>\n\
                     </td>\n{tail}</tr>\n",
                    crate::vendor::ruby_datetime::naive_time_iso8601(backup.created_at),
                    escape_once_html(&formatted),
                    escape_once_html(&formatted),
                )
            })
            .collect();
        format!(
            "<hr class=\"spacer\">\n<div class=\"table-wrapper\">\n<table class=\"table\">\n\
             <thead>\n<tr>\n<th>{}</th>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n\
             <tbody>\n{entries}</tbody>\n</table>\n</div>\n",
            escape_once_html(t(view.locale, "exports.archive_takeout.date")),
            escape_once_html(t(view.locale, "exports.archive_takeout.size")),
        )
    };

    format!(
        "<div class=\"table-wrapper\">\n<table class=\"table\">\n<tbody>\n{rows}</tbody>\n\
         </table>\n</div>\n<hr class=\"spacer\">\n<p class=\"muted-hint\">{}</p>\n{request}{backups}",
        t(view.locale, "exports.archive_takeout.hint_html")
    )
}
