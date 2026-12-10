use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    pub events: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.severed_relationships")
}

pub fn render(view: &Index<'_>) -> String {
    let preamble = format!(
        "<p class=\"muted-hint\">{}</p>\n",
        escape_once_html(t(view.locale, "severed_relationships.preamble"))
    );
    if view.events.is_empty() {
        return preamble;
    }
    format!(
        "{preamble}<div class=\"table-wrapper\">\n<table class=\"table\">\n<thead>\n<tr>\n\
         <th>{}</th>\n<th>{}</th>\n<th>{}</th>\n<th>{}</th>\n</tr>\n</thead>\n\
         <tbody>\n{}\n</tbody>\n</table>\n</div>\n",
        escape_once_html(t(view.locale, "exports.archive_takeout.date")),
        escape_once_html(t(view.locale, "severed_relationships.type")),
        escape_once_html(t(view.locale, "severed_relationships.lost_follows")),
        escape_once_html(t(view.locale, "severed_relationships.lost_followers")),
        view.events.concat()
    )
}
