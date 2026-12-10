use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub struct Preview<'a> {
    pub locale: &'a str,
    pub action_path: &'a str,
    pub report_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub moderation_action: &'a str,
    pub account: &'a str,
    pub report_id: i64,
    pub target_local: bool,
    pub spam: bool,
    pub category: &'a str,
    pub rule_texts: &'a [String],
    pub status_rows: &'a [String],
    pub instance: &'a str,
}

pub fn page_title(view: &Preview<'_>) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(
            view.locale,
            "admin.reports.confirm_action",
            &[("acct", view.account)],
        ))
    )
}

fn translated(view: &Preview<'_>, key: &str) -> String {
    t_with(view.locale, key, &[("acct", view.account)])
}

pub fn render(view: &Preview<'_>) -> String {
    let token = view
        .authenticity_token
        .map(|token| {
            format!(
                "<input type=\"hidden\" name=\"authenticity_token\" value=\"{}\" />",
                escape_once_html(token)
            )
        })
        .unwrap_or_default();
    let mut list = format!(
        "<li class=\"warning-hint\">{}</li>\n",
        translated(
            view,
            &format!(
                "admin.reports.summary.actions.{}_html",
                view.moderation_action
            ),
        )
    );
    if view.moderation_action == "suspend" {
        list.push_str(&format!(
            "<li class=\"warning-hint\">{}</li>\n",
            translated(view, "admin.reports.summary.delete_data_html")
        ));
    }
    if matches!(view.moderation_action, "silence" | "suspend") {
        list.push_str(&format!(
            "<li class=\"warning-hint\">{}</li>\n",
            translated(view, "admin.reports.summary.close_reports_html")
        ));
    } else {
        list.push_str(&format!(
            "<li>{}</li>\n",
            t_with(
                view.locale,
                "admin.reports.summary.close_report",
                &[("id", &view.report_id.to_string())],
            )
        ));
    }
    list.push_str(&format!(
        "<li>{}</li>\n",
        translated(view, "admin.reports.summary.record_strike_html")
    ));
    if view.target_local && !view.spam {
        list.push_str(&format!(
            "<li>{}</li>\n",
            translated(view, "admin.reports.summary.send_email_html")
        ));
    }

    let local = if view.target_local {
        let warning_action = match view.moderation_action {
            "delete" => "delete_statuses",
            "mark_as_sensitive" => "mark_statuses_as_sensitive",
            other => other,
        };
        let explanation = if warning_action == "none" {
            String::new()
        } else {
            format!(
                "<p>{}</p>\n",
                t_with(
                    view.locale,
                    &format!("user_mailer.warning.explanation.{warning_action}"),
                    &[("instance", view.instance)],
                )
            )
        };
        let reason = if view.category == "other" {
            String::new()
        } else {
            let mut rules = String::new();
            if view.category == "violation" && !view.rule_texts.is_empty() {
                rules.push_str("<ul class=\"strike-card__rules\">\n");
                for rule in view.rule_texts {
                    rules.push_str(&format!(
                        "<li>\n<span class=\"strike-card__rules__text\">{}</span>\n</li>\n",
                        escape_once_html(rule)
                    ));
                }
                rules.push_str("</ul>\n");
            }
            format!(
                "<p>\n<strong>{}</strong>\n{}\n</p>\n{rules}",
                escape_once_html(t(view.locale, "user_mailer.warning.reason")),
                escape_once_html(t(
                    view.locale,
                    &format!("user_mailer.warning.categories.{}", view.category),
                ))
            )
        };
        let statuses = if view.status_rows.is_empty() {
            String::new()
        } else {
            let mut rows = String::new();
            for row in view.status_rows {
                rows.push_str(&format!(
                    "<div class=\"strike-card__statuses-list__item\">\n{row}\n</div>\n"
                ));
            }
            format!(
                "<p>\n<strong>{}</strong>\n</p>\n<div class=\"strike-card__statuses-list\">\n{rows}</div>\n",
                escape_once_html(t(view.locale, "user_mailer.warning.statuses"))
            )
        };
        format!(
            "<p class=\"hint\">{}</p>\n<div class=\"strike-card\">\n{explanation}\
             <div class=\"fields-group\">\n<textarea placeholder=\"{}\" name=\"text\" id=\"text\">\n</textarea>\n</div>\n{reason}{statuses}</div>\n<hr class=\"spacer\">\n",
            translated(view, "admin.reports.summary.preview_preamble_html"),
            escape_once_html(t(view.locale, "admin.reports.summary.warning_placeholder")),
        )
    } else {
        String::new()
    };

    format!(
        "<form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{token}\
         <input value=\"{}\" type=\"hidden\" name=\"moderation_action\" id=\"moderation_action\" />\n\
         <p class=\"hint\">{}</p>\n<ul class=\"hint\">\n{list}</ul>\n<hr class=\"spacer\">\n{local}\
         <div class=\"actions\">\n<a class=\"button button-secondary\" href=\"{}\">{}</a>\n\
         <button name=\"confirm\" type=\"submit\" class=\"button\">{}</button>\n</div>\n</form>",
        escape_once_html(view.action_path),
        escape_once_html(view.moderation_action),
        translated(
            view,
            &format!(
                "admin.reports.summary.action_preambles.{}_html",
                view.moderation_action
            ),
        ),
        escape_once_html(view.report_path),
        escape_once_html(t(view.locale, "admin.reports.cancel")),
        escape_once_html(t(view.locale, "admin.reports.confirm")),
    )
}
