use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct LocalAccount<'a> {
    pub locale: &'a str,
    pub avatar_link: Option<&'a str>,
    pub header_link: Option<&'a str>,
    pub role_name: &'a str,
    pub change_role_link: &'a str,
    pub email_rowspan: usize,
    pub email: &'a str,
    pub change_email_link: &'a str,
    pub same_email_domain_link: &'a str,
    pub add_email_domain_block_link: Option<&'a str>,
    pub unconfirmed_email: Option<&'a str>,
    pub confirmed: bool,
    pub resend_confirmation_link: &'a str,
    pub security_rowspan: usize,
    pub two_factor_enabled: bool,
    /// The `%td` holding the 2FA or sign-in token link; upstream omits the cell without one.
    pub security_link: Option<&'a str>,
    pub reset_password_link: Option<&'a str>,
    pub locale_name: &'a str,
    pub joined_iso8601: &'a str,
    pub joined_label: &'a str,
    pub ip_rows: &'a str,
    pub activity: Option<(&'a str, &'a str)>,
    pub invited_by_link: Option<&'a str>,
}

fn media_row(label: &str, link: &str) -> String {
    format!(
        "<tr>\n<th>{}</th>\n<td>{}</td>\n<td></td>\n</tr>\n",
        escape_once_html(label),
        link,
    )
}

pub fn render(view: &LocalAccount<'_>) -> String {
    let mut out = String::new();
    if let Some(link) = view.avatar_link {
        out.push_str(&media_row(t(view.locale, "admin.accounts.avatar"), link));
    }
    if let Some(link) = view.header_link {
        out.push_str(&media_row(t(view.locale, "admin.accounts.header"), link));
    }
    let role_action = if view.change_role_link.is_empty() {
        String::new()
    } else {
        format!("{}\n", view.change_role_link)
    };
    out.push_str(&format!(
        "<tr>\n<th>{}</th>\n<td>\n{}\n</td>\n<td>\n{}</td>\n</tr>\n",
        escape_once_html(t(view.locale, "admin.accounts.role")),
        escape_once_html(view.role_name),
        role_action,
    ));
    out.push_str(&format!(
        "<tr>\n<th rowspan=\"{}\">{}</th>\n<td rowspan=\"{}\">{}</td>\n<td>{}</td>\n</tr>\n<tr>\n<td>{}</td>\n</tr>\n",
        view.email_rowspan,
        escape_once_html(t(view.locale, "admin.accounts.email")),
        view.email_rowspan,
        escape_once_html(view.email),
        view.change_email_link,
        view.same_email_domain_link,
    ));
    if let Some(link) = view.add_email_domain_block_link {
        out.push_str(&format!("<tr>\n<td>{link}</td>\n</tr>\n"));
    }
    if let Some(email) = view.unconfirmed_email {
        out.push_str(&format!(
            "<tr>\n<th>{}</th>\n<td>{}</td>\n<td></td>\n</tr>\n",
            escape_once_html(t(view.locale, "admin.accounts.unconfirmed_email")),
            escape_once_html(email),
        ));
    }
    let email_status = if view.confirmed {
        t(view.locale, "admin.accounts.confirmed")
    } else {
        t(view.locale, "admin.accounts.confirming")
    };
    out.push_str(&format!(
        "<tr>\n<th>{}</th>\n<td>\n{}\n</td>\n<td>{}</td>\n</tr>\n",
        escape_once_html(t(view.locale, "admin.accounts.email_status")),
        escape_once_html(email_status),
        view.resend_confirmation_link,
    ));
    let security = if view.two_factor_enabled {
        t(
            view.locale,
            "admin.accounts.security_measures.password_and_2fa",
        )
    } else {
        t(
            view.locale,
            "admin.accounts.security_measures.only_password",
        )
    };
    let link = view
        .security_link
        .map(|link| format!("<td>\n{link}\n</td>\n"))
        .unwrap_or_default();
    out.push_str(&format!(
        "<tr>\n<th rowspan=\"{}\">{}</th>\n<td rowspan=\"{}\">\n{}\n</td>\n{}</tr>\n",
        view.security_rowspan,
        escape_once_html(t(view.locale, "admin.accounts.security")),
        view.security_rowspan,
        escape_once_html(security),
        link,
    ));
    if let Some(link) = view.reset_password_link {
        out.push_str(&format!("<tr>\n<td>\n{link}\n</td>\n</tr>\n"));
    }
    out.push_str(&format!(
        "<tr>\n<th>{}</th>\n<td>{}</td>\n<td></td>\n</tr>\n<tr>\n<th>{}</th>\n<td>\n<time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>\n</td>\n<td></td>\n{}\n</tr>\n",
        escape_once_html(
            crate::vendor::simple_form::translate(view.locale, "labels.defaults.locale")
                .unwrap_or("Locale"),
        ),
        escape_once_html(view.locale_name),
        escape_once_html(t(view.locale, "admin.accounts.joined")),
        escape_once_html(view.joined_iso8601),
        escape_once_html(view.joined_label),
        escape_once_html(view.joined_label),
        view.ip_rows,
    ));
    let activity = view
        .activity
        .map(|(iso, label)| {
            format!(
                "<time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>\n",
                escape_once_html(iso),
                escape_once_html(label),
                escape_once_html(label),
            )
        })
        .unwrap_or_default();
    out.push_str(&format!(
        "<tr>\n<th>{}</th>\n<td>\n{}</td>\n<td></td>\n</tr>\n",
        escape_once_html(t(view.locale, "admin.accounts.most_recent_activity")),
        activity,
    ));
    if let Some(link) = view.invited_by_link {
        out.push_str(&format!(
            "<tr>\n<th>{}</th>\n<td>{}</td>\n<td></td>\n</tr>\n",
            escape_once_html(t(view.locale, "admin.accounts.invited_by")),
            link,
        ));
    }
    out
}
