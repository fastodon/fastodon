use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Invite<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub copy_input: &'a str,
    pub uses: i64,
    pub max_uses: Option<i64>,
    pub assets: &'a Assets,
    pub valid_for_use: bool,
    pub expires_at: Option<(&'a str, &'a str)>,
    pub delete_link: &'a str,
}

pub fn render(view: &Invite<'_>) -> String {
    let middle = if view.valid_for_use {
        let limit = match view.max_uses {
            Some(max) => format!(" / {max}\n"),
            None => "\n".to_owned(),
        };
        let expiry = match view.expires_at {
            Some((iso, formatted)) => format!(
                "<time class=\"formatted\" datetime=\"{}\" title=\"{}\">\n{}\n</time>\n",
                escape_once_html(iso),
                escape_once_html(formatted),
                escape_once_html(formatted)
            ),
            None => "∞\n".to_owned(),
        };
        format!(
            "<td>\n{}\n{}\n{limit}</td>\n<td>\n{expiry}</td>\n",
            material_symbol(view.assets, "person"),
            view.uses
        )
    } else {
        format!(
            "<td colspan=\"2\">\n{}\n</td>\n",
            escape_once_html(t(view.locale, "invites.expired"))
        )
    };
    let action = if view.delete_link.is_empty() {
        "<td>\n</td>\n".to_owned()
    } else {
        format!("<td>\n{}\n</td>\n", view.delete_link)
    };

    format!(
        "<tr id=\"invite_{}\">\n<td>\n<div class=\"input-copy\">\n\
         <div class=\"input-copy__wrapper\">\n{}\n</div>\n\
         <button class=\"button\" type=\"button\">{}</button>\n</div>\n</td>\n\
         {middle}{action}</tr>\n",
        view.id,
        view.copy_input,
        escape_once_html(t(view.locale, "generic.copy"))
    )
}
