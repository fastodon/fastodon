use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde_json::json;

use crate::error::AppResult;
use crate::vendor::action_controller;
use crate::vendor::ox_dump::{Document, Element, Instruct};
use crate::AppState;

pub const XML_CONTENT_TYPE: &str = "application/xrd+xml";

pub const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";

pub const EXPIRES_IN: i64 = 3 * 24 * 60 * 60;

pub const XRD_NAMESPACE: &str = "http://docs.oasis-open.org/ns/xri/xrd-1.0";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/.well-known/host-meta", get(show))
        .route("/.well-known/host-meta.json", get(show_json))
}

pub fn webfinger_template(routes: &crate::config::Routes) -> String {
    format!("{}?resource={{uri}}", routes.webfinger_url())
}

pub fn xml_body(template: &str) -> String {
    let mut document = Document::new();
    let mut instruct = Instruct::new("xml");
    instruct.set("version", "1.0").set("encoding", "UTF-8");
    document.push_instruct(instruct);

    let mut link = Element::new("Link");
    link.set("rel", "lrdd").set("template", template);

    let mut xrd = Element::new("XRD");
    xrd.set("xmlns", XRD_NAMESPACE);
    xrd.push_element(link);
    document.push_element(xrd);

    // Only the configured host goes in, which cannot hold a control character.
    crate::vendor::ox_dump::dump(&document).expect("host-meta holds no invalid XML characters")
}

fn wants_json(env: &crate::support::action_dispatch::request::RequestEnv) -> bool {
    crate::support::action_dispatch::mime::formats(&env.mime_negotiation())
        .first()
        .and_then(|format| format.symbol.as_deref())
        == Some("json")
}

async fn show(
    State(state): State<AppState>,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> AppResult<Response> {
    if wants_json(&env) {
        return show_json(State(state)).await;
    }

    let template = webfinger_template(&state.runtime.renderer.ctx.routes);
    let mut response = ([(CONTENT_TYPE, XML_CONTENT_TYPE)], xml_body(&template)).into_response();
    action_controller::expires_in(&mut response, EXPIRES_IN, true);
    Ok(response)
}

async fn show_json(State(state): State<AppState>) -> AppResult<Response> {
    let template = webfinger_template(&state.runtime.renderer.ctx.routes);
    let body = crate::vendor::active_support_json::encode(&json!({
        "links": [{ "rel": "lrdd", "template": template }]
    }));
    let mut response = ([(CONTENT_TYPE, JSON_CONTENT_TYPE)], body).into_response();
    action_controller::expires_in(&mut response, EXPIRES_IN, true);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_is_the_ox_dump_the_view_builds() {
        assert_eq!(
            xml_body("https://host.example/.well-known/webfinger?resource={uri}"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <XRD xmlns=\"http://docs.oasis-open.org/ns/xri/xrd-1.0\">\n\
             \x20\x20<Link rel=\"lrdd\" template=\"https://host.example/.well-known/webfinger?resource={uri}\"/>\n\
             </XRD>\n"
        );
        let mut env = crate::support::action_dispatch::request::RequestEnv::default();
        env.rack_env.insert(
            "HTTP_ACCEPT".to_owned(),
            "application/xml;q=0.2, application/activity+json;q=0.8".to_owned(),
        );
        assert!(wants_json(&env));
    }
}
