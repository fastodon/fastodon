use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    /// `current_user.two_factor_enabled?`.
    pub two_factor_enabled: bool,
    pub require_2fa: bool,
    pub domain: &'a str,
    pub assets: &'a Assets,
    /// The OTP row's links: edit and delete once enabled, add otherwise.
    pub otp_links: &'a [String],
    pub webauthn_link: &'a str,
    /// `current_user.otp_backup_codes.present?`.
    pub has_recovery_codes: bool,
    pub recovery_codes_path: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.two_factor_authentication")
}

/// Only with two-factor enabled, and not when the role requires it (the block is then empty,
/// which `content_for?` treats as absent).
pub fn heading_actions(
    locale: &str,
    two_factor_enabled: bool,
    require_2fa: bool,
    disable_path: &str,
) -> Option<String> {
    if !two_factor_enabled || require_2fa {
        return None;
    }
    Some(format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(
                locale,
                "two_factor_authentication.disable"
            ))),
            disable_path,
            &[
                (
                    "class".to_owned(),
                    AttrValue::str("button button--destructive")
                ),
                ("method".to_owned(), AttrValue::str("post")),
            ],
        )
    ))
}

pub fn render(view: &Index<'_>) -> String {
    let requirement = if view.two_factor_enabled && view.require_2fa {
        format!(
            "<div class=\"flash-message\">{}</div>\n<p class=\"hint\">\n\
             <span class=\"positive-hint\">\n{}\n&nbsp;\n{}\n</span>\n</p>\n",
            escape_once_html(&t_with(
                view.locale,
                "two_factor_authentication.role_requirement",
                &[("domain", view.domain)],
            )),
            material_symbol(view.assets, "check"),
            escape_once_html(t(view.locale, "two_factor_authentication.enabled")),
        )
    } else {
        String::new()
    };

    let recovery = if view.has_recovery_codes {
        format!(
            "<hr class=\"spacer\">\n<h3 class=\"heading-medium\">{}</h3>\n\
             <p class=\"muted-hint\">{}</p>\n<hr class=\"spacer\">\n<div class=\"simple_form\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "two_factor_authentication.recovery_codes")),
            escape_once_html(t(
                view.locale,
                "two_factor_authentication.lost_recovery_codes"
            )),
            action_view::link_to(
                Some(&Content::text(t(
                    view.locale,
                    "two_factor_authentication.generate_recovery_codes"
                ))),
                view.recovery_codes_path,
                &[
                    ("data-method".to_owned(), AttrValue::str("post")),
                    ("class".to_owned(), AttrValue::str("button button--block")),
                ],
            ),
        )
    } else {
        String::new()
    };

    format!(
        "{requirement}<div class=\"table-wrapper\">\n<table class=\"table\">\n<thead>\n<tr>\n\
         <th>{}</th>\n<th></th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>{}</td>\n<td>\n{}</td>\n</tr>\n\
         <tr>\n<td>{}</td>\n<td>\n{}\n</td>\n</tr>\n</tbody>\n</table>\n</div>\n{recovery}",
        escape_once_html(t(view.locale, "two_factor_authentication.methods")),
        escape_once_html(t(view.locale, "two_factor_authentication.otp")),
        view.otp_links
            .iter()
            .map(|link| format!("{link}\n"))
            .collect::<String>(),
        escape_once_html(t(view.locale, "two_factor_authentication.webauthn")),
        view.webauthn_link,
    )
}
