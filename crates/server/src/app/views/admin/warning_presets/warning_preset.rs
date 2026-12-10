use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, truncate};
use crate::vendor::ruby_string::is_blank;

pub struct WarningPreset<'a> {
    pub locale: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub action_category: &'a str,
    pub edit_path: &'a str,
    pub delete_link: &'a str,
}

pub fn render(view: &WarningPreset<'_>) -> String {
    let heading = if is_blank(view.title) {
        truncate(view.text)
    } else {
        escape_once_html(view.title)
    };

    // `action_category?`: a blank category reads as all actions.
    let category = if is_blank(view.action_category) {
        "all_actions"
    } else {
        view.action_category
    };
    let badge = format!(
        "<span class=\"information-badge\">{}</span>",
        escape_once_html(t(
            view.locale,
            &format!("admin.warning_presets.dropdown.{category}")
        ))
    );

    format!(
        "<div class=\"announcements-list__item\">\n\
         <a class=\"announcements-list__item__title\" href=\"{}\">{heading}\n{badge}\n</a>\
         <div class=\"announcements-list__item__action-bar\">\n\
         <div class=\"announcements-list__item__meta\">\n{}\n</div>\n\
         <div class=\"announcements-list__item__actions\">\n{}\n</div>\n</div>\n</div>\n",
        escape_once_html(view.edit_path),
        truncate(view.text),
        view.delete_link
    )
}
