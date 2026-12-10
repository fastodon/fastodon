use crate::app::helpers::application_helper::material_symbol_with;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct RuleTranslation<'a> {
    pub locale: &'a str,
    pub text: &'a str,
    pub hint: Option<&'a str>,
    pub assets: &'a Assets,
}

pub fn render(view: &RuleTranslation<'_>) -> String {
    let hint = view
        .hint
        .filter(|hint| !hint.is_empty())
        .map(|hint| {
            format!(
                "<div class=\"rules-list__hint\" tabIndex=\"-1\">\n\
                 <span class=\"rules-list__hint-text\">{}</span>\n\
                 <button aria-expanded=\"false\" class=\"rules-list__toggle-button\" hidden type=\"button\">\n\
                 {}\n{}\n<span class=\"sr-only\">{}</span>\n</button>\n</div>\n",
                escape_once_html(hint),
                material_symbol_with(view.assets, "keyboard_arrow_up", Some("icon-collapse"), &[], true),
                material_symbol_with(view.assets, "more_horiz", Some("icon-expand"), &[], true),
                escape_once_html(t(view.locale, "auth.rules.read_more"))
            )
        })
        .unwrap_or_default();

    format!(
        "<li>\n<div class=\"rules-list__text\">{}</div>\n{hint}</li>\n",
        escape_once_html(view.text)
    )
}
