use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Show<'a> {
    pub locale: &'a str,
    pub require_2fa: bool,
    pub domain: &'a str,
    pub setup_path: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.two_factor_authentication")
}

pub fn render(view: &Show<'_>) -> String {
    let requirement = if view.require_2fa {
        format!(
            "<div class=\"flash-message\">{}</div>\n",
            escape_once_html(&t_with(
                view.locale,
                "two_factor_authentication.role_requirement",
                &[("domain", view.domain)],
            ))
        )
    } else {
        String::new()
    };

    format!(
        "{requirement}<div class=\"simple_form\">\n<p class=\"hint\">{}</p>\n\
         <hr class=\"spacer\">\n{}\n</div>\n",
        t(view.locale, "otp_authentication.description_html"),
        action_view::link_to(
            Some(&Content::text(t(view.locale, "otp_authentication.setup"))),
            view.setup_path,
            &[
                ("data-method".to_owned(), AttrValue::str("post")),
                ("class".to_owned(), AttrValue::str("button button--block")),
            ],
        ),
    )
}
