use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct StatusContent<'a> {
    pub locale: &'a str,
    pub spoiler_present: bool,
    pub spoiler_html: &'a str,
    pub content_html: &'a str,
    pub attachments: &'a str,
}

pub fn render(view: &StatusContent<'_>) -> String {
    let content = format!("<div class=\"status__content\">{}</div>", view.content_html);

    if view.spoiler_present {
        format!(
            "<details><summary data-hide=\"{}\" data-show=\"{}\"><strong>\n{}\n</strong></summary>\
             {content}{}</details>\n",
            escape_once_html(t(view.locale, "statuses.content_warnings.hide")),
            escape_once_html(t(view.locale, "statuses.content_warnings.show")),
            view.spoiler_html,
            view.attachments,
        )
    } else {
        format!("{content}{}\n", view.attachments)
    }
}
