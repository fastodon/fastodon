use std::net::IpAddr;

use mastodon::app::lib::request::{self, Error, Headers, Proxy, Transport};
use mastodon::vendor::cidr::Cidr;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/request.json")).expect("fixture parses")
}

fn assert_same<E: std::fmt::Debug>(recorded: &Value, actual: Result<String, E>, label: &str) {
    match (recorded, actual) {
        (Value::String(expected), Ok(actual)) => assert_eq!(&actual, expected, "{label}"),
        (Value::Object(_), Err(_)) => {}
        (Value::String(expected), Err(error)) => {
            panic!("{label}: upstream produced {expected:?}, port failed with {error:?}")
        }
        (Value::Object(map), Ok(actual)) => panic!(
            "{label}: upstream raised {:?}, port produced {actual:?}",
            map.get("raise")
        ),
        (recorded, actual) => panic!("{label}: upstream {recorded:?}, port {actual:?}"),
    }
}

#[test]
fn the_constants_match() {
    let fixture = fixture();
    let timeout = &fixture["timeout"];
    assert_eq!(
        timeout["connect_timeout"].as_u64(),
        Some(request::CONNECT_TIMEOUT_SECONDS)
    );
    assert_eq!(
        timeout["read_timeout"].as_u64(),
        Some(request::READ_TIMEOUT_SECONDS)
    );
    assert_eq!(
        timeout["write_timeout"].as_u64(),
        Some(request::WRITE_TIMEOUT_SECONDS)
    );
    assert_eq!(
        timeout["read_deadline"].as_u64(),
        Some(request::READ_DEADLINE_SECONDS)
    );
    assert_eq!(
        fixture["read_deadline"].as_u64(),
        Some(request::READ_DEADLINE_SECONDS)
    );
    assert_eq!(
        fixture["safe_preserved_chars"].as_str().map(str::as_bytes),
        Some(request::SAFE_PRESERVED_CHARS)
    );
}

#[test]
fn the_wire_url_matches_the_real_normalizer() {
    let fixture = fixture();
    let rows = fixture["wire_urls"].as_array().expect("wire_urls");
    assert!(rows.len() > 50);

    let mut raised = 0usize;
    let mut valid = 0usize;
    for row in rows {
        let url = row["url"].as_str().expect("url");
        assert_eq!(
            request::is_valid_url(url),
            row["valid"].as_bool().expect("valid"),
            "valid_url?({url:?})"
        );
        if row["valid"].as_bool() == Some(true) {
            valid += 1;
        }
        if row["normalized"].is_object() {
            raised += 1;
        }
        assert_same(
            &row["normalized"],
            request::wire_url(url),
            &format!("wire_url({url:?})"),
        );
    }
    assert!(raised >= 4, "only {raised} rejecting rows");
    assert!(valid >= 40, "only {valid} valid rows");
}

#[test]
fn the_headers_match_including_their_order() {
    let fixture = fixture();
    let user_agent = fixture["user_agent"].as_str().expect("user_agent");

    for case in fixture["headers"].as_array().expect("headers") {
        let name = case["name"].as_str().unwrap();
        let verb = case["verb"].as_str().unwrap();

        let recorded = case["headers"].as_object().expect("headers object");
        let host = recorded
            .get("Host")
            .and_then(Value::as_str)
            .expect("Host header");

        // `Request#headers`: a body's digest is merged in only as an attempt is sent, which
        // `request_transport::signed_requests_match_ruby_on_the_wire` covers.
        let mut headers = Headers::common(user_agent, host, "PLACEHOLDER", verb);
        headers.add("Accept", "application/jrd+json, application/json");

        assert!(
            case["date_header_present"].as_bool().unwrap(),
            "{name}: upstream always sets Date"
        );
        assert_eq!(
            headers.get("Date"),
            Some("PLACEHOLDER"),
            "{name}: Date is set"
        );

        let ported: Vec<(String, String)> = headers
            .as_slice()
            .iter()
            .filter(|(key, _)| key != "Date")
            .cloned()
            .collect();
        let expected: Vec<(String, String)> = recorded
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
            .collect();
        assert_eq!(ported, expected, "{name}: headers and order");
    }
}

fn proxy_from(value: &Value) -> Option<Proxy> {
    let map = value.as_object()?;
    let address = map.get("proxy_address")?.as_str()?.to_owned();
    let port = map.get("proxy_port")?.as_u64()? as u16;
    Some(Proxy {
        address,
        port,
        username: None,
        password: None,
    })
}

#[test]
fn the_hidden_service_and_proxy_gates_match() {
    let fixture = fixture();
    let mut blocked = 0usize;
    let mut proxied = 0usize;

    for group in fixture["gates"].as_array().expect("gates") {
        let transport = Transport {
            access_to_hidden_service: group["access_to_hidden_service"].as_bool().unwrap(),
            proxy: proxy_from(&group["proxy"]),
            hidden_proxy: proxy_from(&group["hidden_proxy"]),
        };
        let name = group["name"].as_str().unwrap();

        for row in group["rows"].as_array().unwrap() {
            let url = row["url"].as_str().unwrap();
            let wire = request::wire_url(url).expect("these URLs all normalize");
            let host = mastodon::vendor::addressable_uri::Uri::parse_str(&wire)
                .unwrap()
                .host()
                .unwrap()
                .to_owned();

            if row.get("construct").is_some() {
                blocked += 1;
                assert!(
                    transport.blocks_hidden_service(&host),
                    "{name}/{url}: upstream refused to construct"
                );
                continue;
            }

            assert!(
                !transport.blocks_hidden_service(&host),
                "{name}/{url}: upstream constructed fine"
            );
            assert_eq!(
                request::is_hidden_service(&host),
                row["hidden_service"].as_bool().unwrap(),
                "{name}/{url}: hidden_service?"
            );
            assert_eq!(
                transport.use_proxy(&host),
                row["use_proxy"].as_bool().unwrap(),
                "{name}/{url}: use_proxy?"
            );
            assert_eq!(
                transport.proxy_for(&host).cloned(),
                proxy_from(&row["proxy_url"]),
                "{name}/{url}: proxy_url"
            );
            if row["use_proxy"].as_bool() == Some(true) {
                proxied += 1;
            }
        }
    }
    assert!(
        blocked >= 5 && proxied >= 5,
        "{blocked} blocked, {proxied} proxied"
    );
}

#[test]
fn the_ssrf_gate_matches_over_every_address_and_exception_set() {
    let fixture = fixture();
    let mut allowed = 0usize;
    let mut rejected = 0usize;

    for group in fixture["ssrf"].as_array().expect("ssrf") {
        let name = group["name"].as_str().unwrap();
        let exceptions: Vec<Cidr> = group["exceptions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|range| {
                let text = range.as_str().unwrap();
                Cidr::parse(match text {
                    "127.0.0.0" => "127.0.0.0/8",
                    "169.254.169.254" => "169.254.169.254/32",
                    other => other,
                })
                .expect("valid CIDR")
            })
            .collect();

        for row in group["rows"].as_array().unwrap() {
            let address: IpAddr = row["address"].as_str().unwrap().parse().expect("IP");
            let actual = request::check_private_address(address, "example.com", &exceptions);
            match row["result"].as_str() {
                Some("allowed") => {
                    allowed += 1;
                    assert_eq!(actual, Ok(()), "{name}/{address}: upstream allowed");
                }
                _ => {
                    rejected += 1;
                    assert_eq!(
                        actual,
                        Err(Error::PrivateNetworkAddress("example.com".into())),
                        "{name}/{address}: upstream rejected"
                    );
                }
            }
        }
    }
    assert!(
        allowed >= 12 && rejected >= 40,
        "{allowed} allowed, {rejected} rejected"
    );
}

#[test]
fn the_body_caps_match() {
    let fixture = fixture();
    let mut enforced = 0usize;

    for case in fixture["client_limit"].as_array().expect("client_limit") {
        let name = case["name"].as_str().unwrap();
        let chunks: Vec<Vec<u8>> = case["chunks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|chunk| chunk.as_str().unwrap().as_bytes().to_vec())
            .collect();
        let content_length = case["content_length"].as_u64().map(|n| n as usize);
        let limit = case["limit"].as_u64().unwrap() as usize;

        assert_same(
            &case["truncated_body"],
            Ok::<_, ()>(
                String::from_utf8(request::truncated_body(chunks.clone(), limit))
                    .expect("fixture bodies are UTF-8"),
            ),
            &format!("{name}: truncated_body"),
        );

        let actual = request::body_with_limit(chunks, content_length, limit)
            .map(|bytes| String::from_utf8(bytes).expect("UTF-8"));
        if case["body_with_limit"].is_object() {
            enforced += 1;
        }
        assert_same(
            &case["body_with_limit"],
            actual,
            &format!("{name}: body_with_limit"),
        );
    }
    assert!(enforced >= 3, "only {enforced} rows hit a limit");
}
