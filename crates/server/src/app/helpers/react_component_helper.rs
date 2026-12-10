use serde_json::Value;

use crate::vendor::action_view::{self, AttrValue, Content};

pub fn react_component(name: &str, props: &Value, content: Option<&str>) -> String {
    component("component", name, props, content)
}

pub fn react_admin_component(name: &str, props: &Value) -> String {
    component("admin-component", name, props, None)
}

fn component(key: &str, name: &str, props: &Value, content: Option<&str>) -> String {
    let attributes = action_view::data_attributes(&[
        (key, AttrValue::str(camelize(name))),
        ("props", AttrValue::str(props.to_string())),
    ]);
    action_view::tag("div", content.map(Content::safe).as_ref(), &attributes)
}

fn camelize(value: &str) -> String {
    let lower = crate::app::lib::activitypub::camelize_lower(value);
    let mut characters = lower.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foundational_view_helpers_match_the_upstream_shapes() {
        let props = serde_json::json!({ "one": "two" });
        assert_eq!(
            react_component("name", &props, None),
            "<div data-component=\"Name\" data-props=\"{&quot;one&quot;:&quot;two&quot;}\"></div>"
        );
        assert_eq!(
            react_component("media_gallery", &props, Some("<nav>ok</nav>")),
            "<div data-component=\"MediaGallery\" data-props=\"{&quot;one&quot;:&quot;two&quot;}\"><nav>ok</nav></div>"
        );
        assert_eq!(
            react_admin_component("name", &props),
            "<div data-admin-component=\"Name\" data-props=\"{&quot;one&quot;:&quot;two&quot;}\"></div>"
        );

        let mut flash = serde_json::Map::new();
        flash.insert("notice".to_owned(), Value::String("shown".to_owned()));
        flash.insert("internal".to_owned(), Value::String("hidden".to_owned()));
        let visible = crate::app::helpers::flashes_helper::user_facing_flashes(&flash);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible["notice"], "shown");

        assert_eq!(
            crate::app::helpers::instance_helper::site_hostname("example.com"),
            Some("example.com".to_owned())
        );
        assert_eq!(
            crate::app::helpers::instance_helper::description_for_sign_up(
                Some("alice"),
                "Invited by %{name}.",
                "Join us.",
                "Create an account."
            ),
            "Invited by alice. Create an account."
        );
        assert!(crate::app::helpers::instance_helper::use_mask_icon(None));

        assert_eq!(crate::app::helpers::media_player_helper::PLAYER_HEIGHT, 380);
        assert_eq!(crate::app::helpers::media_player_helper::PLAYER_WIDTH, 670);
    }
}
