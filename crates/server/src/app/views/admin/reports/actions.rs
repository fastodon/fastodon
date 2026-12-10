//! `admin/reports/_actions.html.haml`: the actions available on an unresolved report. Every
//! moderation action links to the target account's moderation action form.

use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

/// The `can?` checks of the partial, for the target account and its user.
#[derive(Debug, Clone, Copy, Default)]
pub struct Permissions {
    pub warn: bool,
    pub enable: bool,
    pub disable: bool,
    pub unsensitive: bool,
    pub sensitive: bool,
    pub unsilence: bool,
    pub silence: bool,
    pub suspend: bool,
}

pub struct Actions<'a> {
    pub locale: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub report_id: i64,
    pub target_account_id: i64,
    /// `report.collections.any? || statuses.any? { (with_media? || with_preview_card?) && !discarded? }`.
    pub show_mark_as_sensitive: bool,
    /// `!(report.collections + statuses).empty?`.
    pub has_posts: bool,
    pub local: bool,
    pub user_approved: bool,
    pub user_disabled: bool,
    pub user_confirmed: bool,
    pub sensitized: bool,
    pub silenced: bool,
    pub suspended_locally: bool,
    pub can: Permissions,
}

fn item(button: &str, description: &str) -> String {
    format!(
        "<div class=\"report-actions__item\">\n<div class=\"report-actions__item__button\">\n{button}\
         </div>\n<div class=\"report-actions__item__description\">\n{description}\n</div>\n</div>\n"
    )
}

/// `link_to label, path, attributes`: the attributes come before `href`.
fn link(label: &str, path: &str, attributes: &str) -> String {
    format!(
        "<a{attributes} href=\"{}\">{}</a>\n",
        escape_once_html(path),
        escape_once_html(label)
    )
}

/// `link_to label, path, method: :post, class: 'button'`.
fn post_link(label: &str, path: &str) -> String {
    link(
        label,
        path,
        " class=\"button\" rel=\"nofollow\" data-method=\"post\"",
    )
}

pub fn render(view: &Actions<'_>) -> String {
    let locale = view.locale;
    let account = view.target_account_id;
    let report = view.report_id;
    // `new_admin_account_moderation_action_path(report.target_account_id, report_id: report.id, type:)`.
    let new_action = |kind: &str| {
        format!("/admin/accounts/{account}/moderation_action/new?report_id={report}&type={kind}")
    };
    let can_act_on_account = !view.local || view.user_approved;

    let mut body = item(
        &post_link(
            t(locale, "admin.reports.mark_as_resolved"),
            &format!("/admin/reports/{report}/resolve"),
        ),
        t(locale, "admin.reports.actions.resolve_description_html"),
    );

    if view.show_mark_as_sensitive {
        body.push_str(&item(
            &link(
                t(locale, "admin.reports.mark_as_sensitive"),
                &new_action("mark_as_sensitive"),
                " name=\"mark_as_sensitive\" class=\"button\"",
            ),
            t(
                locale,
                "admin.reports.actions.mark_as_sensitive_description_html",
            ),
        ));
    }

    let (disabled, title) = if view.has_posts {
        ("", "")
    } else {
        (
            " disabled=\"disabled\"",
            t(locale, "admin.reports.actions_no_posts"),
        )
    };
    body.push_str(&item(
        &link(
            t(locale, "admin.reports.delete_and_resolve"),
            &new_action("delete"),
            &format!(
                " name=\"delete\" class=\"button button--destructive\"{disabled} title=\"{}\"",
                escape_once_html(title)
            ),
        ),
        t(locale, "admin.reports.actions.delete_description_html"),
    ));

    if view.local && view.user_approved {
        if view.can.warn {
            body.push_str(&item(
                &link(
                    t(locale, "admin.accounts.warn"),
                    &new_action("none"),
                    " class=\"button\"",
                ),
                t(locale, "admin.reports.actions.warn_description_html"),
            ));
        }
        if view.user_disabled && view.can.enable {
            let label = if view.user_confirmed {
                "admin.accounts.enable"
            } else {
                "admin.accounts.enable_unconfirmed"
            };
            body.push_str(&item(
                &post_link(
                    t(locale, label),
                    &format!("/admin/accounts/{account}/enable"),
                ),
                t(locale, "admin.reports.actions.disable_description_html"),
            ));
        } else if view.can.disable {
            body.push_str(&item(
                &link(
                    t(locale, "admin.accounts.disable"),
                    &new_action("disable"),
                    " class=\"button\"",
                ),
                t(locale, "admin.reports.actions.disable_description_html"),
            ));
        }
    }

    // The upstream key is misspelt.
    let sensitive_description = t(
        locale,
        "admin.reports.actions.force_sensitive_descption_html",
    );
    if view.sensitized && view.can.unsensitive {
        body.push_str(&item(
            &post_link(
                t(locale, "admin.accounts.undo_sensitized"),
                &format!("/admin/accounts/{account}/unsensitive"),
            ),
            sensitive_description,
        ));
    } else if can_act_on_account && view.can.sensitive {
        body.push_str(&item(
            &link(
                t(locale, "admin.accounts.sensitive"),
                &new_action("sensitive"),
                " class=\"button\"",
            ),
            sensitive_description,
        ));
    }

    let silence_description = t(locale, "admin.reports.actions.silence_description_html");
    if view.silenced && view.can.unsilence {
        body.push_str(&item(
            &post_link(
                t(locale, "admin.accounts.undo_silenced"),
                &format!("/admin/accounts/{account}/unsilence"),
            ),
            silence_description,
        ));
    } else if can_act_on_account && view.can.silence {
        body.push_str(&item(
            &link(
                t(locale, "admin.accounts.silence"),
                &new_action("silence"),
                " class=\"button\"",
            ),
            silence_description,
        ));
    }

    if can_act_on_account && view.can.suspend {
        let button = if view.suspended_locally {
            format!(
                "<button name=\"suspend\" type=\"submit\" class=\"button button--destructive\" \
                 disabled=\"disabled\">{}</button>\n",
                escape_once_html(t(locale, "admin.accounts.suspend"))
            )
        } else {
            link(
                t(locale, "admin.accounts.perform_full_suspension"),
                &new_action("suspend"),
                " class=\"button button--destructive\"",
            )
        };
        body.push_str(&item(
            &button,
            t(locale, "admin.reports.actions.suspend_description_html"),
        ));
    }

    let token = view
        .authenticity_token
        .map(|token| {
            format!(
                "<input type=\"hidden\" name=\"authenticity_token\" value=\"{}\" />",
                escape_once_html(token)
            )
        })
        .unwrap_or_default();
    // `preview_admin_account_moderation_action_path(account_id: report.target_account_id, report_id: report)`.
    format!(
        "<form action=\"/admin/accounts/{account}/moderation_action/preview?report_id={report}\" \
         accept-charset=\"UTF-8\" method=\"post\">{token}\
         <div class=\"report-actions\">\n{body}</div>\n</form>"
    )
}
