use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const DOCUMENTATION_URL: &str =
    "https://docs.joinmastodon.org/admin/upgrading/#automated_checks";

pub struct Index<'a> {
    pub locale: &'a str,
    pub items: &'a [String],
    pub deprecation: Option<(chrono::NaiveDate, chrono::NaiveDate)>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.software_updates.title")
}

pub fn render(view: &Index<'_>) -> String {
    let link = action_view::link_to(
        Some(&Content::text(t(
            view.locale,
            "admin.software_updates.documentation_link",
        ))),
        DOCUMENTATION_URL,
        &[("target".to_owned(), AttrValue::str("_new"))],
    );

    let warning = view.deprecation.map_or_else(String::new, |(end, today)| {
        let date = end.to_string();
        let (class, key) = if end < today {
            ("alert", "admin.software_updates.unsupported_branch")
        } else {
            ("warning", "admin.software_updates.nearing_eol")
        };
        format!(
            "<div class=\"flash-message {class}\">{}</div>\n",
            escape_once_html(&t_with(view.locale, key, &[("date", &date)]))
        )
    });
    let lead = format!(
        "{warning}<div class=\"simple_form\">\n<p class=\"lead\">\n{}\n{link}\n</p>\n</div>\n\
         <hr class=\"spacer\">\n",
        escape_once_html(t(view.locale, "admin.software_updates.description"))
    );

    if view.items.is_empty() {
        return lead;
    }

    format!(
        "{lead}<div class=\"table-wrapper\">\n<table class=\"table\">\n<thead>\n<tr>\n\
         <th>{}</th>\n<th>{}</th>\n<th></th>\n<th></th>\n</tr>\n</thead>\n\
         <tbody>\n{}\n</tbody>\n</table>\n</div>\n",
        escape_once_html(t(view.locale, "admin.software_updates.version")),
        escape_once_html(t(view.locale, "admin.software_updates.type")),
        view.items.concat()
    )
}
