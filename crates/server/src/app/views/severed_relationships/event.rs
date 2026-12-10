use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub struct Event<'a> {
    pub locale: &'a str,
    pub iso8601: &'a str,
    pub formatted: &'a str,
    pub event_type: &'a str,
    pub target_name: &'a str,
    pub purged: bool,
    pub following_download: &'a str,
    pub followers_download: &'a str,
}

pub fn render(view: &Event<'_>) -> String {
    let event_name = t_with(
        view.locale,
        &format!("severed_relationships.event_type.{}", view.event_type),
        &[("target_name", view.target_name)],
    );
    let counts = if view.purged {
        format!(
            "<td colspan=\"2\">{}</td>\n",
            escape_once_html(t(view.locale, "severed_relationships.purged"))
        )
    } else {
        format!(
            "<td>\n{}\n\n</td>\n<td>\n{}\n\n</td>\n",
            view.following_download, view.followers_download
        )
    };
    format!(
        "<tr>\n<td>\n<time class=\"formatted\" datetime=\"{}\" title=\"{}\">\n{}\n</time>\n</td>\n\
         <td>{}</td>\n{counts}</tr>\n",
        escape_once_html(view.iso8601),
        escape_once_html(view.formatted),
        escape_once_html(view.formatted),
        escape_once_html(&event_name)
    )
}
