use serde_json::{Map, Value};

pub fn user_facing_flashes(flash: &Map<String, Value>) -> Map<String, Value> {
    let mut visible = Map::new();
    for key in ["alert", "error", "notice", "success"] {
        if let Some(value) = flash.get(key) {
            visible.insert(key.to_owned(), value.clone());
        }
    }
    visible
}
