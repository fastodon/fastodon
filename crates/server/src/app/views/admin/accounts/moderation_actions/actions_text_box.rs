//! `admin/accounts/moderation_actions/_actions_text_box.html.haml`: what each action will do,
//! shown for the selected one.

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::accounts::moderation_actions::COMBINED_TYPES;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

/// The report of `params[:report_id]`.
#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub id: i64,
    pub spam: bool,
}

pub struct ActionsTextBox<'a> {
    pub locale: &'a str,
    pub assets: &'a Assets,
    pub pretty_acct: &'a str,
    pub local: bool,
    /// `params[:type]`.
    pub type_param: Option<&'a str>,
    pub report: Option<Report>,
}

pub fn render(view: &ActionsTextBox<'_>) -> String {
    let acct = escape_once_html(view.pretty_acct);
    let html = |key: &str| t_with(view.locale, key, &[("acct", &acct)]);
    let mut out = String::new();
    for kind in COMBINED_TYPES {
        let hidden = if view.type_param == Some(kind) {
            ""
        } else {
            " hidden"
        };
        let mut items = format!(
            "<li class=\"hint\">{}</li>\n",
            html(&format!("admin.reports.summary.actions.{kind}_html"))
        );
        if kind == "suspend" {
            items.push_str(&format!(
                "<li class=\"hint\">{}</li>\n",
                html("admin.reports.summary.delete_data_html")
            ));
        }
        if matches!(kind, "silence" | "suspend") {
            items.push_str(&format!(
                "<li class=\"hint\">{}</li>\n",
                html("admin.reports.summary.close_reports_html")
            ));
        } else if let Some(report) = view.report {
            items.push_str(&format!(
                "<li>{}</li>\n",
                escape_once_html(&t_with(
                    view.locale,
                    "admin.reports.summary.close_report",
                    &[("id", &report.id.to_string())],
                ))
            ));
        }
        if kind != "none" {
            items.push_str(&format!(
                "<li>{}</li>\n",
                html("admin.reports.summary.record_strike_html")
            ));
        }
        // `account.local? && (!report.spam? if report)`: nothing without a report.
        if view.local && view.report.is_some_and(|report| !report.spam) {
            items.push_str(&format!(
                "<li class=\"email\">{}</li>\n",
                html("admin.reports.summary.send_email_html")
            ));
        }
        out.push_str(&format!(
            "<div class=\"flash-message warning left-align{hidden}\" data-type=\"{kind}\">\n\
             <h6 class=\"lower-padding\">{}{}</h6>\n\
             <p class=\"warning-hint indent\">{}</p>\n\
             <ul></ul>\n\
             <div class=\"hint indent\">\n{items}</div>\n</div>\n",
            material_symbol(view.assets, "warning"),
            escape_once_html(t(view.locale, "admin.account_actions.text_box_title")),
            html(&format!(
                "admin.reports.summary.action_preambles.{kind}_html"
            )),
        ));
    }
    out
}
