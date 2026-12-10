use crate::vendor::action_view::escape_once_html;

pub const BODY_CLASSES: &str = "app-body";

pub struct WebApp<'a> {
    pub signed_in: bool,
    pub path: &'a str,
    pub application_server_key: &'a str,
    pub initial_state: &'a str,
    pub application_tag: &'a str,
    pub default_props: &'a serde_json::Value,
    pub logo_path: &'a str,
    pub noscript: &'a str,
}

pub fn header_tags(view: &WebApp<'_>) -> String {
    let initial_path = if view.signed_in {
        format!(
            "<meta content=\"{}\" name=\"initialPath\">\n",
            escape_once_html(view.path)
        )
    } else {
        String::new()
    };
    format!(
        "{initial_path}<meta content=\"{}\" name=\"applicationServerKey\">\n{}\n{}\n",
        escape_once_html(view.application_server_key),
        view.initial_state,
        view.application_tag
    )
}

pub fn render(view: &WebApp<'_>) -> String {
    format!(
        "<div class=\"notranslate app-holder\" data-props=\"{}\" id=\"mastodon\">\n<noscript>\n<img alt=\"Mastodon\" src=\"{}\" />\n<div>\n{}\n</div>\n</noscript>\n</div>\n",
        escape_once_html(&view.default_props.to_string()),
        escape_once_html(view.logo_path),
        view.noscript
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymous_and_signed_in_shells_match_rails() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/shared_web_app.json"
        ))
        .unwrap();
        let props = serde_json::json!({ "locale": "en" });
        let view = |signed_in| WebApp {
            signed_in,
            path: "/terms-of-service",
            application_server_key: "VAPID<&",
            initial_state: "<script id=\"initial-state\">STATE</script>",
            application_tag: "<script src=\"/packs/application.ts\"></script>",
            default_props: &props,
            logo_path: "/packs/images/logo.svg",
            noscript:
                "You need JavaScript. <a href=\"https://joinmastodon.org/apps\">Get an app</a>",
        };
        let anonymous = view(false);
        assert_eq!(
            render(&anonymous),
            fixture["anonymous_body"].as_str().unwrap()
        );
        assert_eq!(
            header_tags(&anonymous),
            fixture["anonymous_header_tags"].as_str().unwrap()
        );
        let signed = view(true);
        assert_eq!(render(&signed), fixture["signed_body"].as_str().unwrap());
        assert_eq!(
            header_tags(&signed),
            fixture["signed_header_tags"].as_str().unwrap()
        );
    }
}
