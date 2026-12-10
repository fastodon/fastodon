use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::layouts::application::{self, Layout};
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const BODY_CLASSES: &str = "modal-layout with-zig-zag-decoration compose-standalone";

pub fn render(layout: &Layout<'_>) -> String {
    format!("{}\n", application::render(layout))
}

pub fn header_tags(public_tag: &str) -> String {
    format!("{public_tag}\n")
}

pub struct AccountHeader<'a> {
    pub avatar_url: &'a str,
    pub local_username_and_domain: &'a str,
    pub destroy_user_session_path: &'a str,
}

pub struct Modal<'a> {
    pub locale: &'a str,
    pub assets: &'a Assets,
    pub account_header: Option<&'a AccountHeader<'a>>,
    pub mascot_url: &'a str,
    pub body: &'a str,
}

fn account_header(locale: &str, assets: &Assets, header: &AccountHeader<'_>) -> String {
    let logout = escape_once_html(t(locale, "applications.logout"));
    format!(
        "<div class=\"account-header\">\n<div class=\"avatar\"><img src=\"{}\" /></div>\n\
         <div class=\"name\">\n{}\n<span class=\"username\">@{}</span>\n</div>\n\
         <a class=\"logout-link icon-button\" title=\"{logout}\" aria-label=\"{logout}\" \
         rel=\"nofollow\" data-method=\"delete\" href=\"{}\">{}\n</a></div>\n",
        escape_once_html(header.avatar_url),
        escape_once_html(t(locale, "users.signed_in_as")),
        escape_once_html(header.local_username_and_domain),
        escape_once_html(header.destroy_user_session_path),
        material_symbol(assets, "logout"),
    )
}

pub fn content(modal: &Modal<'_>) -> String {
    let header = modal
        .account_header
        .map(|header| account_header(modal.locale, modal.assets, header))
        .unwrap_or_default();
    format!(
        "{header}<div class=\"container-alt\">{}</div>\n\
         <div class=\"modal-layout__mastodon\">\n<div>\n<img alt=\"\" draggable=\"false\" src=\"{}\">\n</div>\n</div>\n",
        modal.body,
        escape_once_html(modal.mascot_url)
    )
}
