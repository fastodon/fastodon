use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::layouts::application::{self, Layout};
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const BODY_CLASSES: &str = "admin";

pub fn render(layout: &Layout<'_>) -> String {
    format!("{}\n", application::render(layout))
}

pub struct Admin<'a> {
    pub locale: &'a str,
    pub root_path: &'a str,
    pub logo: &'a str,
    pub logo_wordmark: &'a str,
    pub assets: &'a Assets,
    pub navigation: &'a str,
    pub flashes: &'a str,
    pub heading: Option<&'a str>,
    pub page_title: &'a str,
    pub heading_actions: Option<&'a str>,
    pub body: &'a str,
}

pub struct HeaderTags<'a> {
    pub initial_state: &'a str,
    pub public_tag: &'a str,
    pub admin_tag: &'a str,
}

pub fn header_tags(tags: &HeaderTags<'_>) -> String {
    format!(
        "{}\n{}\n{}\n",
        tags.initial_state, tags.public_tag, tags.admin_tag
    )
}

pub fn content(admin: &Admin<'_>) -> String {
    let root = escape_once_html(admin.root_path);
    let mut out = String::new();
    out.push_str(&format!(
        "<a class=\"navigation-skip-link\" href=\"#content\">{}</a>\n",
        escape_once_html(t(admin.locale, "admin.skip_to_content"))
    ));
    out.push_str("<div class=\"admin-wrapper\">\n<header class=\"sidebar-wrapper\">\n<div class=\"sidebar-wrapper__inner\">\n<div class=\"sidebar\">\n");
    out.push_str(&format!(
        "<a href=\"{root}\">{}\n</a><div class=\"sidebar__toggle\">\n<div class=\"sidebar__toggle__logo\">\n<a href=\"{root}\">{}\n</a></div>\n",
        admin.logo, admin.logo_wordmark
    ));
    out.push_str(&format!(
        "<a class=\"sidebar__toggle__icon\" aria-label=\"{}\" aria-expanded=\"false\" href=\"#\">{}\n{}\n</a></div>\n",
        escape_once_html(t(admin.locale, "navigation.toggle_menu")),
        material_symbol(admin.assets, "menu"),
        material_symbol(admin.assets, "close")
    ));
    out.push_str(&format!(
        "<nav>\n{}\n</nav>\n</div>\n</div>\n</header>\n",
        admin.navigation
    ));
    out.push_str(
        "<main class=\"content-wrapper\" id=\"content\">\n<div class=\"content\">\n<div class=\"content__heading\">\n",
    );
    match admin.heading {
        Some(heading) => out.push_str(&format!("{heading}\n")),
        None => {
            out.push_str(&format!(
                "<div class=\"content__heading__row\">\n<h1>{}</h1>\n",
                escape_once_html(admin.page_title)
            ));
            if let Some(actions) = admin.heading_actions {
                out.push_str(&format!(
                    "<div class=\"content__heading__actions\">\n{actions}\n</div>\n"
                ));
            }
            out.push_str("</div>\n");
        }
    }
    out.push_str(&format!("</div>\n{}\n{}\n", admin.flashes, admin.body));
    out.push_str("</div>\n</main>\n</div>\n");
    out
}
