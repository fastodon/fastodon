use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_datetime::{localized_date, localized_datetime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppealState {
    None,
    Pending,
    Rejected,
    Approved,
}

pub struct AccountWarning<'a> {
    pub locale: &'a str,
    pub path: &'a str,
    pub action: &'a str,
    pub overruled: bool,
    pub appeal: AppealState,
    pub created_at: chrono::NaiveDateTime,
    pub assets: &'a Assets,
}

pub fn render(view: &AccountWarning<'_>) -> String {
    let indicator = if view.overruled { "success" } else { "failure" };

    let title = t_with(
        view.locale,
        "disputes.strikes.title",
        &[
            (
                "action",
                &escape_once_html(t(
                    view.locale,
                    &format!("disputes.strikes.title_actions.{}", view.action),
                )),
            ),
            (
                "date",
                &escape_once_html(&localized_date(view.created_at.date(), view.locale)),
            ),
        ],
    );

    let mut timestamp = format!(
        "<time class=\"formatted\" datetime=\"{}\">{}</time>\n",
        crate::vendor::ruby_datetime::naive_time_iso8601(view.created_at),
        escape_once_html(&localized_datetime(view.created_at, view.locale))
    );

    let appeal = if view.overruled {
        Some(("positive-hint", "disputes.strikes.your_appeal_approved"))
    } else {
        match view.appeal {
            AppealState::Pending => Some(("warning-hint", "disputes.strikes.your_appeal_pending")),
            AppealState::Rejected => {
                Some(("negative-hint", "disputes.strikes.your_appeal_rejected"))
            }
            _ => None,
        }
    };

    if let Some((class, key)) = appeal {
        timestamp.push_str(&format!(
            "·\n<span class=\"{class}\">{}</span>\n",
            escape_once_html(t(view.locale, key))
        ));
    }

    format!(
        "<a class=\"strike-entry\" href=\"{}\"><div class=\"strike-entry__header\">\n\
         <div class=\"strike-entry__avatar\">\n<div class=\"indicator-icon {indicator}\">\n{}\n</div>\n</div>\n\
         <div class=\"strike-entry__content\">\n<div class=\"strike-entry__title\">\n{title}\n</div>\n\
         <div class=\"strike-entry__timestamp\">\n{timestamp}</div>\n</div>\n</div>\n</a>",
        escape_once_html(view.path),
        material_symbol(view.assets, "warning")
    )
}
