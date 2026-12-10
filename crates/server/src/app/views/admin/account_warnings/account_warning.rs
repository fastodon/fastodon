use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub enum AppealStatus {
    Pending,
    Rejected,
}

pub struct AccountWarning<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub action: &'a str,
    pub author: Option<&'a str>,
    pub target: &'a str,
    pub overruled: bool,
    pub report_id: Option<i64>,
    pub appeal_status: Option<AppealStatus>,
    pub created_at_iso8601: &'a str,
    pub created_at_label: &'a str,
    pub assets: &'a Assets,
}

pub fn render(view: &AccountWarning<'_>) -> String {
    let author = view
        .author
        .unwrap_or_else(|| t(view.locale, "admin.action_logs.deleted_account"));
    let author = format!(
        "<span class=\"username\">{}</span>",
        escape_once_html(author)
    );
    let target = format!(
        "<span class=\"target\">{}</span>",
        escape_once_html(view.target)
    );
    let title = t_with(
        view.locale,
        &format!("admin.strikes.actions.{}", view.action),
        &[("name", &author), ("target", &target)],
    );
    let mut details = String::new();
    if let Some(report_id) = view.report_id {
        details.push_str(&format!(
            "·\n{}\n",
            escape_once_html(&t_with(
                view.locale,
                "admin.reports.report",
                &[("id", &report_id.to_string())],
            ))
        ));
    }
    if view.overruled {
        details.push_str(&format!(
            "·\n<span class=\"positive-hint\">{}</span>\n",
            escape_once_html(t(view.locale, "admin.strikes.appeal_approved"))
        ));
    } else if let Some(status) = view.appeal_status.as_ref() {
        let (class, key) = match status {
            AppealStatus::Pending => ("warning-hint", "admin.strikes.appeal_pending"),
            AppealStatus::Rejected => ("negative-hint", "admin.strikes.appeal_rejected"),
        };
        details.push_str(&format!(
            "·\n<span class=\"{class}\">{}</span>\n",
            escape_once_html(t(view.locale, key))
        ));
    }
    format!(
        "<a class=\"log-entry\" href=\"/disputes/strikes/{}\"><div class=\"log-entry__header\">\n<div class=\"log-entry__avatar\">\n<div class=\"indicator-icon {}\">\n{}\n</div>\n</div>\n<div class=\"log-entry__content\">\n<div class=\"log-entry__title\">\n{}\n</div>\n<div class=\"log-entry__timestamp\">\n<time class=\"formatted\" datetime=\"{}\">\n{}\n</time>\n{}</div>\n</div>\n</div>\n</a>",
        view.id,
        if view.overruled { "success" } else { "failure" },
        material_symbol(view.assets, "warning"),
        title,
        escape_once_html(view.created_at_iso8601),
        escape_once_html(view.created_at_label),
        details,
    )
}
