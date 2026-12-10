use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;

use crate::app::lib::request::{Environment, PreparedRequest, DEFAULT_BODY_LIMIT};
use crate::models::account::field::Field;

pub async fn call(
    field: &mut Field,
    link_back: &str,
    now: NaiveDateTime,
    date: &str,
    environment: &Environment,
) -> bool {
    let Some(url) = field.value_for_verification() else {
        return false;
    };

    let link_back = link_back.to_owned();
    let date = date.to_owned();
    let environment = environment.clone();
    let present = crate::app::lib::request::detached(move || {
        let body = perform_request(&url, &date, &environment);
        link_back_present(body.as_deref(), &link_back, &date, &environment)
    })
    .await;
    if !present {
        return false;
    }

    field.mark_verified(now);
    true
}

fn perform_request(url: &str, date: &str, environment: &Environment) -> Option<String> {
    let mut request = PreparedRequest::new("get", url, date, None, environment).ok()?;
    request.add_headers("Accept", "text/html");

    let mut response = request.perform(None).ok()?;
    if response.code != 200 {
        return None;
    }

    let body = response.truncated_body(DEFAULT_BODY_LIMIT).ok()?;
    Some(String::from_utf8_lossy(&body).into_owned())
}

fn link_back_present(
    body: Option<&str>,
    link_back: &str,
    date: &str,
    environment: &Environment,
) -> bool {
    let Some(body) = body.filter(|body| !is_blank(body)) else {
        return false;
    };

    let hrefs = rel_me_hrefs(body);

    if hrefs.iter().any(|href| {
        href.as_deref()
            .map(crate::vendor::ruby_string::downcase)
            .as_deref()
            == Some(crate::vendor::ruby_string::downcase(link_back).as_str())
    }) {
        return true;
    }

    if hrefs.is_empty() {
        return false;
    }

    link_redirects_back(
        hrefs[0].as_deref().unwrap_or_default(),
        link_back,
        date,
        environment,
    )
}

pub fn rel_me_hrefs(html: &str) -> Vec<Option<String>> {
    let document = crate::vendor::html_parse::parse_document(html);

    document
        .tree
        .nodes()
        .filter_map(|node| node.value().as_element())
        .filter(|element| {
            matches!(element.name(), "a" | "link")
                && element.attr("rel").is_some_and(|rel| {
                    crate::app::lib::nokogiri_handler::link_rel_include(rel, "me")
                })
        })
        .map(|element| element.attr("href").map(str::to_owned))
        .collect()
}

fn link_redirects_back(
    test_url: &str,
    link_back: &str,
    date: &str,
    environment: &Environment,
) -> bool {
    if is_blank(test_url) {
        return false;
    }

    let Ok(mut request) = PreparedRequest::new("head", test_url, date, None, environment) else {
        return false;
    };
    request.no_follow();

    let Ok(response) = request.perform(None) else {
        return false;
    };

    response.location() == Some(link_back)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_anchors_and_links_carrying_rel_me_are_collected_in_order() {
        let html = r#"
            <a href="/first" rel="nofollow">no</a>
            <link href="/second" rel="me">
            <a href="/third" rel="noopener ME">yes</a>
            <a rel="me">no href</a>
        "#;

        assert_eq!(
            rel_me_hrefs(html),
            vec![Some("/second".to_owned()), Some("/third".to_owned()), None]
        );
    }

    #[test]
    fn a_rel_free_element_is_never_collected() {
        assert_eq!(rel_me_hrefs(r#"<a href="/x">x</a>"#), Vec::new());
    }
}
