use crate::app::helpers::application_helper::material_symbol;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Field<'a> {
    pub name: &'a str,
    pub formatted_name: &'a str,
    pub value: &'a str,
    pub verified: bool,
    pub verified_title: &'a str,
    pub assets: &'a Assets,
    pub formatted_value: &'a str,
}

pub fn render(view: &Field<'_>) -> String {
    let class = if view.verified { "verified" } else { "" };
    let verified = if view.verified {
        format!(
            "<span class=\"verified__mark\" title=\"{}\">\n{}\n</span>\n",
            escape_once_html(view.verified_title),
            material_symbol(view.assets, "check")
        )
    } else {
        String::new()
    };
    format!(
        "<dt class=\"emojify\" title=\"{}\">\n{}\n</dt>\n<dd class=\"{}\" title=\"{}\">\n{verified}{}\n</dd>\n",
        escape_once_html(view.name),
        view.formatted_name,
        class,
        escape_once_html(view.value),
        view.formatted_value,
    )
}
