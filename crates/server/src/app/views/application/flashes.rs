use serde_json::{Map, Value};

use crate::app::helpers::flashes_helper::user_facing_flashes;
use crate::vendor::action_view::{self, AttrValue, Content};

pub fn render(flash: &Map<String, Value>) -> String {
    user_facing_flashes(flash)
        .iter()
        .map(|(key, value)| {
            let body = action_view::content_tag("strong", Some(&Content::text(text(value))), &[]);
            format!(
                "{}\n",
                action_view::content_tag(
                    "div",
                    Some(&Content::safe(format!("\n{body}\n"))),
                    &[(
                        "class".to_owned(),
                        AttrValue::List(vec!["flash-message".to_owned(), key.clone()]),
                    )],
                )
            )
        })
        .collect()
}

fn text(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
