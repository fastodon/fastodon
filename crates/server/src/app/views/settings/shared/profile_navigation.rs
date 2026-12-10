use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::simple_navigation::{render_links, Item, Request};

pub struct ProfileNavigation<'a> {
    pub locale: &'a str,
    pub current_path: &'a str,
    pub profile_path: &'a str,
    pub verification_path: &'a str,
    pub featured_tags_path: &'a str,
    pub assets: &'a Assets,
}

pub fn render(view: &ProfileNavigation<'_>) -> String {
    let items = vec![
        Item::new(
            "edit_profile",
            format!(
                "{}{}",
                material_symbol(view.assets, "person"),
                crate::vendor::action_view::escape_once_html(t(
                    view.locale,
                    "settings.edit_profile"
                ))
            ),
            Some(view.profile_path.to_owned()),
        ),
        Item::new(
            "verification",
            format!(
                "{}{}",
                material_symbol(view.assets, "check"),
                crate::vendor::action_view::escape_once_html(t(
                    view.locale,
                    "verification.verification"
                ))
            ),
            Some(view.verification_path.to_owned()),
        ),
        Item::new(
            "featured_tags",
            format!(
                "{}{}",
                material_symbol(view.assets, "tag"),
                crate::vendor::action_view::escape_once_html(t(
                    view.locale,
                    "settings.featured_tags"
                ))
            ),
            Some(view.featured_tags_path.to_owned()),
        ),
    ];

    format!(
        "<div class=\"content__heading__tabs\">\n{}</div>\n",
        render_links(&items, &Request::new(view.current_path.to_owned()))
    )
}
