use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub struct Buttons<'a> {
    pub locale: &'a str,
    pub account_id: i64,
    pub local: bool,
    pub suspended: bool,
    pub deleted: bool,
    pub suspension_origin_remote: bool,
    pub deletion_date: Option<&'a str>,
    pub user_approved: bool,
    pub user_disabled: bool,
    pub user_pending: bool,
    pub user_confirmed: bool,
    pub sensitized: bool,
    pub silenced: bool,
    pub memorial: bool,
    pub can_unsuspend: bool,
    pub can_redownload: bool,
    pub can_destroy: bool,
    pub can_warn: bool,
    pub can_enable: bool,
    pub can_disable: bool,
    pub can_unsensitive: bool,
    pub can_sensitive: bool,
    pub can_unsilence: bool,
    pub can_silence: bool,
    pub can_approve: bool,
    pub can_reject: bool,
    pub can_confirm: bool,
    pub can_suspend: bool,
    pub can_memorialize: bool,
}

fn button(
    label: &str,
    path: &str,
    method: Option<&str>,
    destructive: bool,
    confirm: Option<&str>,
) -> String {
    let class = if destructive {
        "button button--destructive"
    } else {
        "button"
    };
    let attributes = match (method, confirm) {
        (Some("delete"), Some(confirm)) => format!(
            "class=\"{class}\" data-confirm=\"{}\" rel=\"nofollow\" data-method=\"delete\"",
            escape_once_html(confirm),
        ),
        (Some(method), Some(confirm)) => format!(
            "data-confirm=\"{}\" class=\"{class}\" rel=\"nofollow\" data-method=\"{}\"",
            escape_once_html(confirm),
            escape_once_html(method),
        ),
        (Some(method), None) => format!(
            "class=\"{class}\" rel=\"nofollow\" data-method=\"{}\"",
            escape_once_html(method),
        ),
        (None, _) => format!("class=\"{class}\""),
    };
    format!(
        "<a {attributes} href=\"{}\">{}</a>",
        escape_once_html(path),
        escape_once_html(label),
    )
}

fn action_path(id: i64, action: &str) -> String {
    format!("/admin/accounts/{id}/moderation_action/new?type={action}")
}

pub fn render(view: &Buttons<'_>) -> String {
    let id = view.account_id;
    let sure = t(view.locale, "admin.accounts.are_you_sure");
    if view.suspended {
        let hint_key = match (view.suspension_origin_remote, view.deletion_date) {
            (true, Some(_)) => "admin.accounts.remote_suspension_reversible_hint_html",
            (true, None) => "admin.accounts.remote_suspension_irreversible",
            (false, Some(_)) => "admin.accounts.suspension_reversible_hint_html",
            (false, None) => "admin.accounts.suspension_irreversible",
        };
        let hint = match view.deletion_date {
            Some(date) => t_with(
                view.locale,
                hint_key,
                &[(
                    "date",
                    &format!("<strong>{}</strong>", escape_once_html(date)),
                )],
            ),
            None => t(view.locale, hint_key).to_owned(),
        };
        let mut out = format!("<hr class=\"spacer\">\n<p class=\"muted-hint\">{hint}</p>\n");
        if view.can_unsuspend {
            out.push_str(&button(
                t(view.locale, "admin.accounts.undo_suspension"),
                &format!("/admin/accounts/{id}/unsuspend"),
                Some("post"),
                false,
                None,
            ));
            out.push('\n');
        }
        if view.can_redownload && view.suspension_origin_remote {
            out.push_str(&button(
                t(view.locale, "admin.accounts.redownload"),
                &format!("/admin/accounts/{id}/redownload"),
                Some("post"),
                false,
                None,
            ));
            out.push('\n');
        } else {
            out.push('\n');
        }
        if view.deletion_date.is_some() && view.can_destroy {
            out.push_str(&button(
                t(view.locale, "admin.accounts.delete"),
                &crate::config::Routes::admin_account_path(id),
                Some("delete"),
                true,
                Some(sure),
            ));
            out.push('\n');
        }
        return out;
    }

    if view.deleted {
        let hint_key = if view.deletion_date.is_some() {
            "admin.accounts.deletion_reversible_hint_html"
        } else {
            "admin.accounts.deletion_irreversible"
        };
        let hint = match view.deletion_date {
            Some(date) => t_with(
                view.locale,
                hint_key,
                &[(
                    "date",
                    &format!("<strong>{}</strong>", escape_once_html(date)),
                )],
            ),
            None => t(view.locale, hint_key).to_owned(),
        };
        return format!("<hr class=\"spacer\">\n<p class=\"muted-hint\">{hint}</p>\n");
    }

    let mut primary = String::new();
    if view.local && view.user_approved {
        if view.can_warn {
            primary.push_str(&button(
                t(view.locale, "admin.accounts.warn"),
                &action_path(id, "none"),
                None,
                false,
                None,
            ));
            primary.push('\n');
        }
        if view.user_disabled && view.can_enable {
            let label = if view.user_confirmed {
                "admin.accounts.enable"
            } else {
                "admin.accounts.enable_unconfirmed"
            };
            primary.push_str(&button(
                t(view.locale, label),
                &format!("/admin/accounts/{id}/enable"),
                Some("post"),
                false,
                None,
            ));
            primary.push('\n');
        } else if !view.user_disabled && view.can_disable {
            primary.push_str(&button(
                t(view.locale, "admin.accounts.disable"),
                &action_path(id, "disable"),
                None,
                false,
                None,
            ));
            primary.push('\n');
        }
    }
    if view.sensitized {
        if view.can_unsensitive {
            primary.push_str(&button(
                t(view.locale, "admin.accounts.undo_sensitized"),
                &format!("/admin/accounts/{id}/unsensitive"),
                Some("post"),
                false,
                None,
            ));
            primary.push('\n');
        }
    } else if (!view.local || view.user_approved) && view.can_sensitive {
        primary.push_str(&button(
            t(view.locale, "admin.accounts.sensitive"),
            &action_path(id, "sensitive"),
            None,
            false,
            None,
        ));
        primary.push('\n');
    }
    if view.silenced {
        if view.can_unsilence {
            primary.push_str(&button(
                t(view.locale, "admin.accounts.undo_silenced"),
                &format!("/admin/accounts/{id}/unsilence"),
                Some("post"),
                false,
                None,
            ));
            primary.push('\n');
        }
    } else if (!view.local || view.user_approved) && view.can_silence {
        primary.push_str(&button(
            t(view.locale, "admin.accounts.silence"),
            &action_path(id, "silence"),
            None,
            false,
            None,
        ));
        primary.push('\n');
    }
    if view.local && view.user_pending {
        if view.can_approve {
            primary.push_str(&button(
                t(view.locale, "admin.accounts.approve"),
                &format!("/admin/accounts/{id}/approve"),
                Some("post"),
                false,
                Some(sure),
            ));
            primary.push('\n');
        }
        if view.can_reject {
            primary.push_str(&button(
                t(view.locale, "admin.accounts.reject"),
                &format!("/admin/accounts/{id}/reject"),
                Some("post"),
                true,
                Some(sure),
            ));
            primary.push('\n');
        }
    }
    if view.local && !view.user_confirmed && view.can_confirm {
        primary.push_str(&button(
            t(view.locale, "admin.accounts.confirm"),
            &format!("/admin/accounts/{id}/confirmation"),
            Some("post"),
            false,
            None,
        ));
        primary.push('\n');
    }
    if (!view.local || view.user_approved) && view.can_suspend {
        primary.push_str(&button(
            t(view.locale, "admin.accounts.perform_full_suspension"),
            &action_path(id, "suspend"),
            None,
            false,
            None,
        ));
        primary.push('\n');
    }

    let mut secondary = String::new();
    if view.local {
        if !view.memorial && view.user_approved && view.can_memorialize {
            secondary.push_str(&button(
                t(view.locale, "admin.accounts.memorialize"),
                &format!("/admin/accounts/{id}/memorialize"),
                Some("post"),
                true,
                Some(sure),
            ));
            secondary.push('\n');
        }
    } else if view.can_redownload {
        secondary.push_str(&button(
            t(view.locale, "admin.accounts.redownload"),
            &format!("/admin/accounts/{id}/redownload"),
            Some("post"),
            false,
            None,
        ));
        secondary.push('\n');
    }

    format!(
        "<div class=\"action-buttons\">\n<div>\n{primary}</div>\n<div>\n{secondary}</div>\n</div>\n"
    )
}
