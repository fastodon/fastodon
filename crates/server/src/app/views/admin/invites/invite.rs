use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Valid,
    Expired,
    Invalid,
}

pub struct Invite<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub copy_input: &'a str,
    pub username: &'a str,
    pub avatar_url: &'a str,
    pub uses: i64,
    pub max_uses: Option<i64>,
    pub assets: &'a Assets,
    pub status: Status,
    pub expires_at: Option<(&'a str, &'a str)>,
    pub delete_link: &'a str,
}

pub fn render(view: &Invite<'_>) -> String {
    let limit = match view.max_uses {
        Some(max) => format!(" / {max}\n"),
        None => "\n".to_owned(),
    };

    let tail = match view.status {
        Status::Valid => {
            let expiry = match view.expires_at {
                Some((iso, formatted)) => format!(
                    "<time class=\"formatted\" datetime=\"{}\" title=\"{}\">\n{}\n</time>\n",
                    escape_once_html(iso),
                    escape_once_html(formatted),
                    escape_once_html(formatted)
                ),
                None => "∞\n".to_owned(),
            };
            format!("<td>\n{expiry}</td>\n<td>\n{}\n</td>\n", view.delete_link)
        }
        Status::Expired => format!(
            "<td colspan=\"2\">\n{}\n</td>\n",
            escape_once_html(t(view.locale, "invites.expired"))
        ),
        Status::Invalid => format!(
            "<td colspan=\"2\">\n{}\n</td>\n",
            escape_once_html(t(view.locale, "invites.invalid"))
        ),
    };

    format!(
        "<tr id=\"invite_{}\">\n<td>\n<div class=\"input-copy\">\n\
         <div class=\"input-copy__wrapper\">\n{}\n</div>\n\
         <button class=\"button\" type=\"button\">{}</button>\n</div>\n</td>\n\
         <td>\n<div class=\"name-tag\">\n\
         <img alt=\"\" width=\"16\" height=\"16\" class=\"avatar\" src=\"{}\" />\n\
         <span class=\"username\">{}</span>\n</div>\n</td>\n\
         <td>\n{}\n{}\n{limit}</td>\n{tail}</tr>\n",
        view.id,
        view.copy_input,
        escape_once_html(t(view.locale, "generic.copy")),
        escape_once_html(view.avatar_url),
        escape_once_html(view.username),
        material_symbol(view.assets, "person"),
        view.uses
    )
}
