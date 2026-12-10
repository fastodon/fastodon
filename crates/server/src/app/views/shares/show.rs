use crate::vendor::action_view::escape_once_html;

pub const COMPOSE_ID: &str = "mastodon-compose";

pub fn default_props(locale: &str) -> String {
    serde_json::json!({ "locale": locale }).to_string()
}

pub fn header_tags(initial_state: &str, share_tag: &str) -> String {
    format!("{initial_state}\n{share_tag}\n")
}

pub fn render(locale: &str) -> String {
    format!(
        "<div data-props=\"{}\" id=\"{COMPOSE_ID}\"></div>\n",
        escape_once_html(&default_props(locale))
    )
}
