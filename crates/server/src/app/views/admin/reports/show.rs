use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count_or, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const TITLE_KEY: &str = "admin.reports.report";

pub struct Batch<'a> {
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub add_path: &'a str,
    pub removable: bool,
    pub remove_label: &'a str,
    pub rows: &'a str,
    pub empty: bool,
    pub nothing_here: &'a str,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub forwarded_explanation: bool,
    pub header_card: &'a str,
    pub header_details: &'a str,
    pub reason_selector: &'a str,
    pub comment: Option<&'a str>,
    pub assets: &'a Assets,
    pub statuses_open: bool,
    pub statuses_count: i64,
    pub statuses: Batch<'a>,
    pub collections_open: bool,
    pub collections_count: i64,
    pub collections: Batch<'a>,
    pub actions: Option<&'a str>,
    pub actions_description_key: &'a str,
    pub action_logs: Option<&'a str>,
    pub report_notes: &'a str,
    pub note_form: &'a str,
}

pub fn page_title(locale: &str, id: i64) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, TITLE_KEY, &[("id", &id.to_string())]))
    )
}

pub fn heading_actions(locale: &str, unresolved: bool, path: &str) -> String {
    let key = if unresolved {
        "admin.reports.mark_as_resolved"
    } else {
        "admin.reports.mark_as_unresolved"
    };
    format!(
        "<a class=\"button\" rel=\"nofollow\" data-method=\"post\" href=\"{}\">{}</a>\n",
        escape_once_html(path),
        escape_once_html(t(locale, key))
    )
}

fn batch_details(
    locale: &str,
    assets: &Assets,
    summary: &str,
    open: bool,
    batch: &Batch<'_>,
) -> String {
    let token = batch
        .authenticity_token
        .map(|token| {
            format!(
                "<input type=\"hidden\" name=\"authenticity_token\" value=\"{}\" />",
                escape_once_html(token)
            )
        })
        .unwrap_or_default();

    let remove = if batch.removable {
        format!(
            "<button name=\"remove_from_report\" type=\"submit\" class=\"table-action-link\">{}{}</button>\n",
            material_symbol(assets, "close"),
            escape_once_html(batch.remove_label)
        )
    } else {
        String::new()
    };

    let body = if batch.empty {
        format!("{}\n", batch.nothing_here)
    } else {
        format!("{}\n", batch.rows)
    };

    format!(
        "<details{}>\n<summary>\n{}\n</summary>\n\
         <form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{token}\
         <div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n</label>\n\
         <div class=\"batch-table__toolbar__actions\">\n\
         <a class=\"table-action-link\" href=\"{}\">{}{}</a>\n{remove}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form></details>\n",
        if open { " open=\"open\"" } else { "" },
        escape_once_html(summary),
        escape_once_html(batch.batch_path),
        escape_once_html(batch.add_path),
        material_symbol(assets, "add"),
        escape_once_html(t(locale, "admin.reports.add_to_report")),
    )
}

pub fn render(view: &Show<'_>) -> String {
    let forwarded = if view.forwarded_explanation {
        format!(
            "<div class=\"flash-message\">{}</div>\n",
            escape_once_html(t(
                view.locale,
                "admin.reports.forwarded_replies_explanation"
            ))
        )
    } else {
        String::new()
    };

    let comment = view.comment.map(|html| html.to_owned()).unwrap_or_default();

    let actions = match view.actions {
        Some(actions) => format!(
            "<hr class=\"spacer\">\n<p id=\"actions\">{}</p>\n{actions}\n",
            t(view.locale, view.actions_description_key)
        ),
        None => String::new(),
    };

    let action_logs = match view.action_logs {
        Some(logs) => format!(
            "<hr class=\"spacer\">\n<h3>{}</h3>\n<div class=\"report-notes\">\n{logs}\n</div>\n",
            escape_once_html(t(view.locale, "admin.reports.action_log"))
        ),
        None => String::new(),
    };

    format!(
        "{forwarded}<div class=\"report-header\">\n{}\n{}\n</div>\n<hr class=\"spacer\">\n\
         <h3>{}</h3>\n<p>{}</p>\n{}\n{comment}\n<hr class=\"spacer\">\n\
         <h3>\n{}\n<small class=\"section-skip-link\">\n<a href=\"#actions\">{}\n{}\n</a></small>\n</h3>\n\
         <p>\n{}\n</p>\n{}{}{actions}{action_logs}<hr class=\"spacer\">\n<h3>{}</h3>\n<p>{}</p>\n\
         <div class=\"report-notes\">\n{}\n</div>\n{}",
        view.header_card,
        view.header_details,
        escape_once_html(t(view.locale, "admin.reports.category")),
        t(view.locale, "admin.reports.category_description_html"),
        view.reason_selector,
        escape_once_html(t(view.locale, "admin.reports.reported_content")),
        material_symbol(view.assets, "keyboard_double_arrow_down"),
        escape_once_html(t(view.locale, "admin.reports.skip_to_actions")),
        t(view.locale, "admin.reports.statuses_description_html"),
        batch_details(
            view.locale,
            view.assets,
            &t_count_or(view.locale, "admin.reports.statuses", view.statuses_count),
            view.statuses_open,
            &view.statuses,
        ),
        batch_details(
            view.locale,
            view.assets,
            &t_count_or(
                view.locale,
                "admin.reports.collections",
                view.collections_count
            ),
            view.collections_open,
            &view.collections,
        ),
        escape_once_html(t(view.locale, "admin.reports.notes.title")),
        t(view.locale, "admin.reports.notes_description_html"),
        view.report_notes,
        view.note_form,
    )
}
