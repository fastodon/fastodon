use crate::vendor::action_view::escape_once_html;

pub const STATUS_ID: &str = "mastodon-status";

pub fn render(locale: &str, status_id: i64) -> String {
    let props = serde_json::json!({ "locale": locale, "id": status_id.to_string() }).to_string();
    format!(
        "<div data-props=\"{}\" id=\"{STATUS_ID}\"></div>\n",
        escape_once_html(&props)
    )
}
