use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct Counters<'a> {
    pub locale: &'a str,
    pub account_id: i64,
    pub statuses_count: &'a str,
    pub media_size: &'a str,
    pub followers_count: &'a str,
    pub reports_count: &'a str,
    pub targeted_reports_count: &'a str,
    pub login_status: &'a str,
    pub local: bool,
}

/// The account fields `_counters.html.haml` reads for the login status.
pub struct LoginState {
    pub suspended: bool,
    pub deleted: bool,
    pub local: bool,
    pub memorial: bool,
    pub silenced: bool,
    pub sensitized: bool,
    /// `(approved, disabled, confirmed)` of the account's user, if it has one.
    pub user: Option<(bool, bool, bool)>,
}

/// The `admin.accounts.*` key of the login status. The `user_*?` delegations allow nil.
pub fn login_status_key(state: &LoginState) -> &'static str {
    let approved = state.user.is_some_and(|(approved, _, _)| approved);
    let disabled = state.user.is_some_and(|(_, disabled, _)| disabled);
    let confirmed = state.user.is_some_and(|(_, _, confirmed)| confirmed);
    if state.suspended {
        "admin.accounts.suspended"
    } else if state.deleted || (state.local && state.user.is_none()) {
        "admin.accounts.deleted"
    } else if state.memorial {
        "admin.accounts.memorialized"
    } else if state.silenced {
        "admin.accounts.silenced"
    } else if state.local && !approved {
        "admin.accounts.pending"
    } else if state.local && disabled {
        "admin.accounts.disabled"
    } else if state.local && !confirmed {
        "admin.accounts.confirming"
    } else if state.sensitized {
        "admin.accounts.sensitive"
    } else {
        "admin.accounts.no_limits_imposed"
    }
}

fn item(path: &str, number: &str, label: &str) -> String {
    format!(
        "<div>\n<a href=\"{path}\"><div class=\"dashboard__counters__num\">{number}</div>\n<div class=\"dashboard__counters__label\">{label}</div>\n</a></div>\n",
        path = escape_once_html(path),
        number = escape_once_html(number),
        label = escape_once_html(label),
    )
}

pub fn render(view: &Counters<'_>) -> String {
    let account = view.account_id;
    let relationship_path = if view.local {
        format!("/admin/accounts/{account}/relationships?location&relationship=followed_by")
    } else {
        format!("/admin/accounts/{account}/relationships?location=local&relationship=followed_by")
    };
    let status = view.login_status;
    format!(
        "<div class=\"dashboard__counters admin-account-counters\">\n{}{}{}{}{}<div>\n<a href=\"/admin/action_logs?target_account_id={account}\"><div class=\"dashboard__counters__text\">\n{status}\n</div>\n<div class=\"dashboard__counters__label\">{login}</div>\n</a></div>\n</div>",
        item(
            &format!("/admin/accounts/{account}/statuses?"),
            view.statuses_count,
            t(view.locale, "admin.accounts.statuses"),
        ),
        item(
            &format!("/admin/accounts/{account}/statuses?media=true"),
            view.media_size,
            t(view.locale, "admin.accounts.media_attachments"),
        ),
        item(
            &relationship_path,
            view.followers_count,
            t(view.locale, "admin.accounts.followers"),
        ),
        item(
            &format!("/admin/reports?account_id={account}"),
            view.reports_count,
            t(view.locale, "admin.accounts.show.created_reports"),
        ),
        item(
            &format!("/admin/reports?target_account_id={account}"),
            view.targeted_reports_count,
            t(view.locale, "admin.accounts.show.targeted_reports"),
        ),
        status = escape_once_html(status),
        login = escape_once_html(t(view.locale, "admin.accounts.login_status")),
    ) + "\n"
}
