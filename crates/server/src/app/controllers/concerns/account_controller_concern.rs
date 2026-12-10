use crate::config::routes::{with_query, Routes};
use crate::vendor::link_header::{Link, LinkHeader};

pub const FOLLOW_PER_PAGE: i64 = 12;

pub fn webfinger_account_url(routes: &Routes, webfinger_resource: &str) -> String {
    with_query(
        &routes.webfinger_url(),
        &[("resource", Some(webfinger_resource.to_owned()))],
    )
}

pub fn link_headers(routes: &Routes, webfinger_resource: &str, actor_uri: &str) -> String {
    LinkHeader {
        links: vec![
            Link {
                href: webfinger_account_url(routes, webfinger_resource),
                attr_pairs: vec![
                    ("rel".to_owned(), "lrdd".to_owned()),
                    ("type".to_owned(), "application/jrd+json".to_owned()),
                ],
            },
            Link {
                href: actor_uri.to_owned(),
                attr_pairs: vec![
                    ("rel".to_owned(), "alternate".to_owned()),
                    ("type".to_owned(), "application/activity+json".to_owned()),
                ],
            },
        ],
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_header_carries_the_lrdd_and_actor_links() {
        let routes = Routes::new("example.test", true);
        assert_eq!(
            link_headers(
                &routes,
                "acct:alice@example.test",
                "https://example.test/users/alice"
            ),
            "<https://example.test/.well-known/webfinger?resource=acct%3Aalice%40example.test>; \
             rel=\"lrdd\"; type=\"application/jrd+json\", \
             <https://example.test/users/alice>; rel=\"alternate\"; \
             type=\"application/activity+json\""
        );
    }
}
