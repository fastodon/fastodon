use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct Links<'a> {
    pub locale: &'a str,
    pub user_signed_in: bool,
    pub confirmed: bool,
    pub unconfirmed_email: bool,
    pub controller_name: &'a str,
    pub login_link: &'a str,
    pub edit_user_registration_path: &'a str,
    pub available_sign_up_url: &'a str,
    pub new_user_password_path: &'a str,
    pub new_user_confirmation_path: &'a str,
    pub destroy_user_session_path: &'a str,
}

pub fn item(href: &str, text: &str, delete: bool) -> String {
    let method = if delete {
        " data-method=\"delete\""
    } else {
        ""
    };
    format!(
        "<li><a{method} href=\"{}\">{}</a></li>\n",
        escape_once_html(href),
        escape_once_html(text)
    )
}

pub fn render(links: &Links<'_>) -> String {
    let mut items = String::new();

    if links.user_signed_in {
        items.push_str(&item(
            links.edit_user_registration_path,
            t(links.locale, "settings.account_settings"),
            false,
        ));
    } else {
        if links.controller_name != "sessions" {
            items.push_str(&format!("<li>{}</li>\n", links.login_link));
        }
        if links.controller_name != "registrations" {
            items.push_str(&item(
                links.available_sign_up_url,
                t(links.locale, "auth.register"),
                false,
            ));
        }
        if links.controller_name != "passwords" && links.controller_name != "registrations" {
            items.push_str(&item(
                links.new_user_password_path,
                t(links.locale, "auth.forgot_password"),
                false,
            ));
        }
    }

    if links.controller_name != "confirmations"
        && (!links.user_signed_in || !links.confirmed || links.unconfirmed_email)
    {
        items.push_str(&item(
            links.new_user_confirmation_path,
            t(links.locale, "auth.didnt_get_confirmation"),
            false,
        ));
    }

    if links.user_signed_in {
        items.push_str(&item(
            links.destroy_user_session_path,
            t(links.locale, "auth.logout"),
            true,
        ));
    }

    format!("<ul class=\"no-list\">\n{items}</ul>\n")
}
