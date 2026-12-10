use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::escape_once_html;

pub struct SelfDestruct<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    pub user_signed_in: bool,
    pub controller_name: &'a str,
    pub login_link: &'a str,
    pub edit_user_registration_path: &'a str,
    pub new_user_password_path: &'a str,
    pub destroy_user_session_path: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "self_destruct.title")
}

fn link(href: &str, text: &str, delete: bool) -> String {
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

pub fn render(view: &SelfDestruct<'_>) -> String {
    let lead = t_with(
        view.locale,
        "self_destruct.lead_html",
        &[("domain", &escape_once_html(view.domain))],
    );

    let mut items = String::new();
    if view.user_signed_in {
        items.push_str(&link(
            view.edit_user_registration_path,
            t(view.locale, "settings.account_settings"),
            false,
        ));
    } else {
        if view.controller_name != "sessions" {
            items.push_str(&format!("<li>{}</li>\n", view.login_link));
        }
        if view.controller_name != "passwords" && view.controller_name != "registrations" {
            items.push_str(&link(
                view.new_user_password_path,
                t(view.locale, "auth.forgot_password"),
                false,
            ));
        }
    }
    if view.user_signed_in {
        items.push_str(&link(
            view.destroy_user_session_path,
            t(view.locale, "auth.logout"),
            true,
        ));
    }

    format!(
        "<div class=\"simple_form\">\n<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{lead}</p>\n</div>\n\
         <div class=\"form-footer\">\n<ul class=\"no-list\">\n{items}</ul>\n</div>\n",
        escape_once_html(t(view.locale, "self_destruct.title"))
    )
}
