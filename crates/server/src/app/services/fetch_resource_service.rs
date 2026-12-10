use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::lib::request::{Environment, PreparedRequest, Signer};
use crate::app::services::activitypub_fetch_remote_actor_service as fetch_remote_actor_service;
use crate::error::AppResult;

pub const ACCEPT_HEADER: &str = "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\", application/activity+json, text/html;q=0.1";

pub const ACTIVITY_STREAM_LINK_TYPES: [&str; 2] = [
    "application/activity+json",
    "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub url: String,
    pub prefetched_body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub resource: Option<Resource>,
    pub response_code: Option<u16>,
}

pub async fn call(
    url: &str,
    date: &str,
    environment: &Environment,
    signer: Option<Signer<'_>>,
    body_limit: usize,
) -> Outcome {
    if is_blank(url) {
        return Outcome::default();
    }

    let url = url.to_owned();
    let date = date.to_owned();
    let environment = environment.clone();
    let signer = signer.cloned();
    crate::app::lib::request::detached(move || {
        let mut outcome = Outcome::default();
        process(
            &url,
            false,
            &date,
            &environment,
            signer.as_ref(),
            body_limit,
            &mut outcome,
        );
        outcome
    })
    .await
}

fn process(
    url: &str,
    terminal: bool,
    date: &str,
    environment: &Environment,
    signer: Option<Signer<'_>>,
    body_limit: usize,
    outcome: &mut Outcome,
) {
    let Ok(mut request) = PreparedRequest::new("get", url, date, None, environment) else {
        return;
    };
    request.add_headers("Accept", ACCEPT_HEADER);
    if terminal {
        request.no_follow();
    }

    let Ok(mut response) = request.perform(signer) else {
        return;
    };

    outcome.response_code = Some(response.code);
    if response.code != 200 {
        return;
    }

    let mime_type = response.mime_type();
    let content_type = response.content_type_header().map(str::to_owned);

    if crate::app::helpers::json_ld_helper::valid_activitypub_content_type(
        mime_type.as_deref(),
        content_type.as_deref(),
    ) {
        let Ok(body) = response.body_with_limit(body_limit) else {
            return;
        };
        let body = String::from_utf8_lossy(&body).into_owned();
        let Some(json) = crate::app::helpers::json_ld_helper::body_to_json(&body, None) else {
            return;
        };

        if !crate::app::helpers::json_ld_helper::supported_context(
            Some(&json),
            crate::app::lib::activitypub_tag_manager::CONTEXT,
        ) || !(is_actor(&json) || is_expected_type(&json))
        {
            return;
        }

        let id = json.get("id").and_then(Value::as_str);
        if id != Some(url) || id != Some(response.url.as_str()) {
            if terminal {
                return;
            }
            let Some(id) = id else {
                return;
            };
            let id = id.to_owned();
            process(&id, true, date, environment, signer, body_limit, outcome);
            return;
        }

        outcome.resource = Some(Resource {
            url: url.to_owned(),
            prefetched_body: body,
        });
        return;
    }

    if terminal {
        return;
    }

    let link_header = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("link"))
        .map(|(_, value)| value.clone());

    if let Some(href) = link_header.as_deref().and_then(alternate_from_link_header) {
        process(&href, true, date, environment, signer, body_limit, outcome);
        if outcome.resource.is_some() {
            return;
        }
    }

    if mime_type.as_deref() != Some("text/html") {
        return;
    }

    let Ok(body) = response.body_with_limit(body_limit) else {
        return;
    };
    let body = String::from_utf8_lossy(&body).into_owned();

    if let Some(href) = alternate_from_html(&body) {
        process(&href, true, date, environment, signer, body_limit, outcome);
    }
}

fn is_actor(json: &Value) -> bool {
    let Some(declared) = json.get("type") else {
        return false;
    };
    fetch_remote_actor_service::SUPPORTED_TYPES
        .iter()
        .any(|kind| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                declared,
                &Value::String((*kind).to_owned()),
            )
        })
}

fn is_expected_type(json: &Value) -> bool {
    let Some(declared) = json.get("type") else {
        return false;
    };
    crate::app::lib::activitypub_activity::SUPPORTED_TYPES
        .iter()
        .chain(crate::app::lib::activitypub_activity::CONVERTED_TYPES.iter())
        .chain(std::iter::once(&"FeaturedCollection"))
        .any(|kind| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                declared,
                &Value::String((*kind).to_owned()),
            )
        })
}

pub fn alternate_from_link_header(header: &str) -> Option<String> {
    let parsed = crate::vendor::link_header::parse(header);

    let link = parsed
        .find_link(&[
            ("rel", "alternate"),
            ("type", ACTIVITY_STREAM_LINK_TYPES[0]),
        ])
        .or_else(|| {
            parsed.find_link(&[
                ("rel", "alternate"),
                ("type", ACTIVITY_STREAM_LINK_TYPES[1]),
            ])
        })?;

    Some(link.href.clone())
}

pub fn alternate_from_html(html: &str) -> Option<String> {
    let document = crate::vendor::html_parse::parse_document(html);

    document
        .tree
        .nodes()
        .filter_map(|node| node.value().as_element())
        .filter(|element| {
            element.name() == "link"
                && element.attr("rel").is_some_and(|rel| {
                    crate::app::lib::nokogiri_handler::link_rel_include(rel, "alternate")
                })
        })
        .find(|element| {
            element
                .attr("type")
                .is_some_and(|kind| ACTIVITY_STREAM_LINK_TYPES.contains(&kind))
        })
        .and_then(|element| element.attr("href"))
        .map(str::to_owned)
}

pub async fn representative_signer(
    pool: &sqlx::PgPool,
    uris: &crate::app::lib::activitypub_tag_manager::Uris,
) -> AppResult<Option<crate::app::lib::http_signature_draft::HttpSignatureDraft>> {
    let account = crate::models::account::representative(pool).await?;
    let target = crate::app::lib::activitypub_tag_manager::Target::Account(
        crate::app::lib::inline_renderer::account_ref(&account),
    );
    let account_uri = uris.uri_for(&target).unwrap_or_else(|| account.uri.clone());
    let Some(key) = crate::models::keypair::local_signing_material(
        pool,
        account.id,
        &account_uri,
        chrono::Utc::now().naive_utc(),
    )
    .await?
    else {
        return Ok(None);
    };
    let Ok(keypair) = openssl::pkey::PKey::private_key_from_pem(key.private_key.as_bytes()) else {
        return Ok(None);
    };

    Ok(Some(
        crate::app::lib::http_signature_draft::HttpSignatureDraft::new(keypair, key.key_id),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_activity_json_link_wins_over_the_ld_json_one() {
        let header = r#"<https://example.com/ld>; rel="alternate"; type="application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"", <https://example.com/ap>; rel="alternate"; type="application/activity+json""#;

        assert_eq!(
            alternate_from_link_header(header).as_deref(),
            Some("https://example.com/ap")
        );
    }

    #[test]
    fn an_ld_json_link_alone_is_still_found() {
        let header = r#"<https://example.com/ld>; rel="alternate"; type="application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"""#;

        assert_eq!(
            alternate_from_link_header(header).as_deref(),
            Some("https://example.com/ld")
        );
    }

    #[test]
    fn a_non_alternate_relation_is_ignored() {
        let header = r#"<https://example.com/ap>; rel="self"; type="application/activity+json""#;

        assert_eq!(alternate_from_link_header(header), None);
    }

    #[test]
    fn html_discovery_reads_the_rel_token_list() {
        let html = r#"<link rel="ALTERNATE nofollow" type="application/activity+json" href="/ap">"#;

        assert_eq!(alternate_from_html(html).as_deref(), Some("/ap"));
    }

    #[test]
    fn html_discovery_requires_a_known_type() {
        let html = r#"<link rel="alternate" type="application/json" href="/x">"#;

        assert_eq!(alternate_from_html(html), None);
    }
}
