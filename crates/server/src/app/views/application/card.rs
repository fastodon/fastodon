use crate::app::helpers::application_helper::material_symbol_with;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Card<'a> {
    pub url: &'a str,
    pub compact: bool,
    pub header_url: &'a str,
    pub avatar_url: &'a str,
    pub display_name: &'a str,
    pub acct: &'a str,
    pub locked: bool,
    pub assets: &'a Assets,
}

pub fn render(card: &Card<'_>) -> String {
    let header = if card.compact {
        String::new()
    } else {
        format!(
            "<div class=\"card__img\">\n<img alt=\"\" src=\"{}\" />\n</div>\n",
            escape_once_html(card.header_url)
        )
    };

    format!(
        "<div class=\"card h-card\">\n<a target=\"_blank\" rel=\"noopener\" href=\"{}\">{header}\
         <div class=\"card__bar\">\n<div class=\"avatar\">\n\
         <img alt=\"\" width=\"48\" height=\"48\" class=\"u-photo\" src=\"{}\" />\n</div>\n\
         <div class=\"display-name\">\n<bdi>\n<strong class=\"emojify p-name\">{}</strong>\n</bdi>\n\
         <span>\n{}\n{}\n</span>\n</div>\n</div>\n</a></div>\n",
        escape_once_html(card.url),
        escape_once_html(card.avatar_url),
        card.display_name,
        escape_once_html(card.acct),
        material_symbol_with(
            card.assets,
            "lock",
            None,
            &if card.locked {
                Vec::new()
            } else {
                vec![("hidden".to_owned(), "true".to_owned())]
            },
            true,
        )
    )
}
