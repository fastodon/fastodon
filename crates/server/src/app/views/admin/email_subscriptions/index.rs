use crate::app::views::admin::email_subscriptions::{actions_list_item, empty_state, subheading};
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Role<'a> {
    pub name: &'a str,
    pub users_count: i64,
    pub edit_link: &'a str,
}

pub struct AccountRow<'a> {
    pub avatar_tag: &'a str,
    pub display_name: &'a str,
    pub status: &'a str,
    pub subscribers: &'a str,
    pub last_email: Option<&'a str>,
    pub open_link: &'a str,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub enabled: bool,
    pub feature_available: bool,
    pub assets: &'a Assets,
    pub roles: &'a [Role<'a>],
    pub manage_roles_link: &'a str,
    pub manage_roles_button: &'a str,
    pub accounts: &'a [AccountRow<'a>],
    pub privacy_policy_link: &'a str,
    pub footer_text_link: &'a str,
    pub disable_link: &'a str,
    pub purge_link: &'a str,
    pub setup_link: &'a str,
}

fn key(suffix: &str) -> String {
    format!("admin.email_subscriptions.{suffix}")
}

fn header(locale: &str, suffix: &str) -> String {
    format!("<th>{}</th>\n", escape_once_html(t(locale, &key(suffix))))
}

fn roles_section(view: &Index<'_>) -> String {
    let title = t(view.locale, &key("roles.title"));
    let lead = t(view.locale, &key("roles.lead"));
    let action = (!view.roles.is_empty()).then_some(view.manage_roles_link);
    let head = subheading(title, Some(lead), action);

    let table = if view.roles.is_empty() {
        empty_state(
            view.assets,
            t(view.locale, &key("roles.empty.no_roles_added")),
            t(view.locale, &key("roles.empty.hint")),
            Some(view.manage_roles_button),
        )
    } else {
        let rows: String = view
            .roles
            .iter()
            .map(|role| {
                format!(
                    "<tr>\n<td>\n{}\n</td>\n<td>\n{}\n</td>\n<td class=\"align-end\">\n{}\n</td>\n</tr>\n",
                    escape_once_html(role.name),
                    role.users_count,
                    role.edit_link,
                )
            })
            .collect();
        format!(
            "<table class=\"table\">\n<thead>\n<tr>\n{}{}<th></th>\n</tr>\n</thead>\n\
             <tbody>\n{rows}</tbody>\n</table>\n",
            header(view.locale, "roles.role_name"),
            header(view.locale, "roles.accounts"),
        )
    };

    format!("{head}<div class=\"table-wrapper\">\n{table}</div>\n")
}

fn accounts_section(view: &Index<'_>) -> String {
    let head = subheading(
        t(view.locale, &key("accounts.title")),
        Some(t(view.locale, &key("accounts.lead"))),
        None,
    );

    let table = if view.accounts.is_empty() {
        empty_state(
            view.assets,
            t(view.locale, &key("accounts.empty.no_lists_yet")),
            t(view.locale, &key("accounts.empty.hint")),
            None,
        )
    } else {
        let rows: String = view
            .accounts
            .iter()
            .map(|account| {
                format!(
                    "<tr>\n<td class=\"valign-middle avatar-column\">\n{}\n</td>\n\
                     <td class=\"valign-middle\">\n<strong>\n<bdi>{}</bdi>\n</strong>\n</td>\n\
                     <td class=\"valign-middle\">\n{}\n</td>\n\
                     <td class=\"valign-middle\">\n{}\n</td>\n\
                     <td class=\"valign-middle\">\n{}\n</td>\n\
                     <td class=\"valign-middle align-end\">\n{}\n</td>\n</tr>\n",
                    account.avatar_tag,
                    escape_once_html(account.display_name),
                    account.status,
                    escape_once_html(account.subscribers),
                    match account.last_email {
                        Some(value) => escape_once_html(value),
                        None => "-".to_owned(),
                    },
                    account.open_link,
                )
            })
            .collect();
        format!(
            "<table class=\"table\">\n<thead>\n<tr>\n<th class=\"avatar-column\"></th>\n\
             {}{}{}{}<th></th>\n</tr>\n</thead>\n<tbody>\n{rows}</tbody>\n</table>\n",
            header(view.locale, "accounts.account"),
            header(view.locale, "accounts.status"),
            header(view.locale, "accounts.subscribers"),
            header(view.locale, "accounts.last_email"),
        )
    };

    format!("{head}<div class=\"table-wrapper\">\n{table}</div>\n")
}

fn compliance_section(view: &Index<'_>) -> String {
    let head = subheading(
        t(view.locale, &key("compliance_settings.title")),
        Some(t(view.locale, &key("compliance_settings.lead"))),
        None,
    );
    format!(
        "{head}<div class=\"actions-list\">\n{}{}</div>\n",
        actions_list_item(
            t(
                view.locale,
                &key("compliance_settings.privacy_policy.title")
            ),
            Some(t(
                view.locale,
                &key("compliance_settings.privacy_policy.hint")
            )),
            view.privacy_policy_link,
        ),
        actions_list_item(
            t(
                view.locale,
                &key("compliance_settings.additional_footer_text.title")
            ),
            Some(t(
                view.locale,
                &key("compliance_settings.additional_footer_text.hint")
            )),
            view.footer_text_link,
        ),
    )
}

fn danger_zone_section(view: &Index<'_>) -> String {
    let head = subheading(t(view.locale, &key("danger_zone.title")), None, None);
    let mut items = actions_list_item(
        t(view.locale, &key("danger_zone.disable_feature.title")),
        Some(t(view.locale, &key("danger_zone.disable_feature.hint"))),
        view.disable_link,
    );
    if !view.accounts.is_empty() {
        items.push_str(&actions_list_item(
            t(view.locale, &key("danger_zone.erase_all_data.title")),
            Some(t(view.locale, &key("danger_zone.erase_all_data.hint"))),
            view.purge_link,
        ));
    }
    format!("{head}<div class=\"actions-list\">\n{items}</div>\n")
}

pub fn render(view: &Index<'_>) -> String {
    if view.enabled {
        format!(
            "<hr class=\"spacer\">\n{}\n<hr class=\"spacer\">\n{}\n<hr class=\"spacer\">\n{}\n\
             <hr class=\"spacer\">\n{}\n",
            roles_section(view),
            accounts_section(view),
            compliance_section(view),
            danger_zone_section(view),
        )
    } else {
        let tail = if view.feature_available {
            format!("{}\n", view.setup_link)
        } else {
            format!(
                "<aside class=\"callout\">\n<div class=\"content\">\n<div class=\"body\">{}</div>\n\
                 </div>\n</aside>\n",
                escape_once_html(t(view.locale, &key("index.disabled.cannot_be_enabled")))
            )
        };
        format!(
            "<hr class=\"spacer\">\n<div class=\"simple_form\">\n<p class=\"lead\">{}</p>\n{tail}</div>\n",
            escape_once_html(t(view.locale, &key("index.disabled.description")))
        )
    }
}
