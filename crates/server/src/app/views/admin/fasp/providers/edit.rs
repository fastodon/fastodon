//! `admin/fasp/providers/edit.html.haml`: the provider's capabilities, each with a link that
//! enables or disables it.

use crate::app::controllers::admin::fasp::capability_activations_controller::capability_activation_path;
use crate::app::helpers::admin_helpers::filter_helper::table_link_to;
use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const TITLE_KEY: &str = "admin.fasp.providers.edit";

pub struct Capability<'a> {
    pub id: i64,
    pub name: &'a str,
    pub enabled: bool,
}

pub struct Edit<'a> {
    pub locale: &'a str,
    pub assets: &'a Assets,
    pub capabilities: &'a [Capability<'a>],
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

fn item(view: &Edit<'_>, capability: &Capability<'_>) -> String {
    let path = capability_activation_path(capability.id);
    let (symbol, action) = if capability.enabled {
        let confirm = t(view.locale, "admin.accounts.are_you_sure");
        (
            "check",
            table_link_to(
                view.assets,
                "power_off",
                t(view.locale, "admin.fasp.capabilities.disable"),
                &path,
                &[("method", "delete"), ("data-confirm", confirm)],
            ),
        )
    } else {
        (
            "power_off",
            table_link_to(
                view.assets,
                "check",
                t(view.locale, "admin.fasp.capabilities.enable"),
                &path,
                &[("method", "post")],
            ),
        )
    };
    format!(
        "<div class=\"announcements-list__item\" id=\"fasp_capability_{}\">\n\
         <span class=\"announcements-list__item__title\">\n{}\n{}\n</span>\n\
         <div class=\"announcements-list__item__action-bar\">\n\
         <div class=\"announcements-list__item__actions\">\n{action}\n</div>\n</div>\n</div>\n",
        capability.id,
        material_symbol(view.assets, symbol),
        escape_once_html(capability.name),
    )
}

pub fn render(view: &Edit<'_>) -> String {
    let items: String = view
        .capabilities
        .iter()
        .map(|capability| item(view, capability))
        .collect();
    format!(
        "<h2>{}</h2>\n<div class=\"announcements-list\">\n{items}</div>\n",
        escape_once_html(t(view.locale, "admin.fasp.providers.capabilities")),
    )
}
