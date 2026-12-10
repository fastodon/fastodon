use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub struct SoftwareUpdate<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub version: &'a str,
    pub kind: &'a str,
    pub urgent: bool,
    pub end_of_support: Option<chrono::NaiveDate>,
    pub today: chrono::NaiveDate,
    pub release_notes_link: &'a str,
}

pub fn render(view: &SoftwareUpdate<'_>) -> String {
    let mut support = String::new();
    if view.urgent {
        support.push_str(&format!(
            "<div class=\"critical\">{}</div>\n",
            escape_once_html(t(view.locale, "admin.software_updates.critical_update"))
        ));
    }
    if let Some(end_of_support) = view.end_of_support {
        let date = end_of_support.to_string();
        let key = if end_of_support < view.today {
            "admin.software_updates.unsupported_since"
        } else {
            "admin.software_updates.supported_until"
        };
        let class = if end_of_support < view.today {
            " class=\"unsupported\""
        } else {
            ""
        };
        support.push_str(&format!(
            "<div{class}>{}</div>\n",
            escape_once_html(&t_with(view.locale, key, &[("date", &date)]))
        ));
    }

    format!(
        "<tr id=\"software_update_{}\">\n<td>{}</td>\n<td>{}</td>\n\
         <td>\n{support}</td>\n\
         <td class=\"release-notes\">\n{}\n</td>\n</tr>\n",
        view.id,
        escape_once_html(view.version),
        escape_once_html(t(
            view.locale,
            &format!("admin.software_updates.types.{}", view.kind)
        )),
        view.release_notes_link
    )
}
