use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;

use mastodon::app::lib::request::{
    self, Environment, Error, PreparedRequest, Transport, TransportError,
};
use mastodon::vendor::cidr::Cidr;

fn serve(responses: Vec<Vec<u8>>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        for response in responses {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut seen = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                seen.push(byte[0]);
                if seen.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let head = String::from_utf8_lossy(&seen).into_owned();
            // Drain the request body, so closing the socket does not reset the connection.
            let length = head
                .split("\r\n")
                .filter_map(|line| line.split_once(": "))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.parse::<usize>().ok())
                .unwrap_or(0);
            let mut body = vec![0u8; length];
            let _ = socket.read_exact(&mut body);
            let _ = tx.send(head);
            let _ = socket.write_all(&response);
            let _ = socket.flush();
            drop(socket);
        }
    });

    (format!("http://127.0.0.1:{port}"), rx)
}

fn loopback_exception() -> Vec<Cidr> {
    vec![Cidr::parse("127.0.0.0/8").expect("cidr")]
}

fn environment(exceptions: Vec<Cidr>) -> Environment {
    Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions,
    }
}

fn get(url: &str, exceptions: Vec<Cidr>) -> Result<PreparedRequest, Error> {
    PreparedRequest::new(
        "get",
        url,
        "Wed, 21 Oct 2015 07:28:00 GMT",
        None,
        &environment(exceptions),
    )
}

#[test]
fn a_content_length_body_round_trips() {
    let (base, heads) = serve(vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: application/json; charset=utf-8\r\n\r\nhello".to_vec(),
    ]);
    let mut request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    request.add_headers("Accept", "application/jrd+json");
    let mut response = request.perform(None).expect("perform");

    assert_eq!(response.code, 200);
    assert_eq!(response.content_length(), Some(5));
    assert_eq!(response.charset(), Some("utf-8"));
    assert_eq!(response.body_with_limit(1024).unwrap(), b"hello");

    let head = heads.recv().expect("head");
    assert!(head.starts_with("GET /x HTTP/1.1\r\n"), "{head}");
    let names: Vec<&str> = head
        .lines()
        .skip(1)
        .filter_map(|line| line.split(':').next())
        .filter(|name| !name.trim().is_empty())
        .collect();
    assert_eq!(
        &names[..4],
        ["User-Agent", "Host", "Date", "Accept-Encoding"],
        "{head}"
    );
    assert!(head.contains("Accept: application/jrd+json"), "{head}");
}

#[test]
fn a_chunked_body_is_dechunked() {
    let (base, _heads) = serve(vec![
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"
            .to_vec(),
    ]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    let mut response = request.perform(None).expect("perform");
    assert_eq!(response.body_with_limit(1024).unwrap(), b"hello world");
}

#[test]
fn a_gzip_body_is_inflated() {
    use flate2::write::GzEncoder;
    use flate2::Compression;

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(b"inflated body").unwrap();
    let compressed = encoder.finish().unwrap();

    let mut response = b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: ".to_vec();
    response.extend_from_slice(compressed.len().to_string().as_bytes());
    response.extend_from_slice(b"\r\n\r\n");
    response.extend_from_slice(&compressed);

    let (base, _heads) = serve(vec![response]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    let mut got = request.perform(None).expect("perform");
    assert_eq!(got.body_with_limit(1024).unwrap(), b"inflated body");
}

#[test]
fn a_body_without_length_or_chunking_reads_until_close() {
    let (base, _heads) = serve(vec![b"HTTP/1.1 200 OK\r\n\r\nuntil close".to_vec()]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    let mut response = request.perform(None).expect("perform");
    assert_eq!(response.content_length(), None);
    assert_eq!(response.body_with_limit(1024).unwrap(), b"until close");
}

#[test]
fn the_body_caps_are_enforced_against_a_live_socket() {
    let (base, _heads) = serve(vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 9999\r\n\r\nshort".to_vec(),
    ]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    let mut response = request.perform(None).expect("perform");
    assert_eq!(
        response.body_with_limit(16),
        Err(Error::ContentLengthExceeded {
            content_length: 9999,
            limit: 16
        })
    );

    let (base, _heads) = serve(vec![
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\naaaaaaaa\r\n8\r\nbbbbbbbb\r\n0\r\n\r\n"
            .to_vec(),
    ]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    let mut response = request.perform(None).expect("perform");
    assert_eq!(
        response.body_with_limit(10),
        Err(Error::BodySizeExceeded { limit: 10 })
    );
}

#[test]
fn a_redirect_is_followed_and_the_host_header_is_updated() {
    let (base, heads) = serve(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /moved\r\nContent-Length: 0\r\n\r\n".to_vec(),
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nthere".to_vec(),
    ]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    let mut response = request.perform(None).expect("perform");
    assert_eq!(response.code, 200);
    assert_eq!(response.body_with_limit(1024).unwrap(), b"there");

    let first = heads.recv().expect("first");
    let second = heads.recv().expect("second");
    assert!(first.starts_with("GET /x "), "{first}");
    assert!(second.starts_with("GET /moved "), "{second}");
}

#[test]
fn more_than_three_hops_is_too_many() {
    let redirect = |to: &str| {
        format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n").into_bytes()
    };
    let (base, _heads) = serve(vec![
        redirect("/a"),
        redirect("/b"),
        redirect("/c"),
        redirect("/d"),
        redirect("/e"),
    ]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    assert_eq!(
        request.perform(None).map(|response| response.code),
        Err(Error::Transport(TransportError::TooManyRedirects))
    );
}

#[test]
fn a_redirect_without_a_location_is_a_state_error() {
    let (base, _heads) = serve(vec![
        b"HTTP/1.1 301 Moved\r\nContent-Length: 0\r\n\r\n".to_vec()
    ]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    assert!(matches!(
        request.perform(None),
        Err(Error::Transport(TransportError::RedirectState(_)))
    ));
}

#[test]
fn a_strict_sensitive_redirect_refuses_to_downgrade_an_unsafe_verb() {
    let (base, _heads) = serve(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /moved\r\nContent-Length: 0\r\n\r\n".to_vec(),
    ]);
    let request = PreparedRequest::new(
        "post",
        &format!("{base}/x"),
        "Wed, 21 Oct 2015 07:28:00 GMT",
        Some(b"{}".to_vec()),
        &environment(loopback_exception()),
    )
    .expect("build");
    assert!(matches!(
        request.perform(None),
        Err(Error::Transport(TransportError::RedirectState(_)))
    ));
}

#[test]
fn see_other_becomes_a_get_without_a_body() {
    let (base, heads) = serve(vec![
        b"HTTP/1.1 303 See Other\r\nLocation: /moved\r\nContent-Length: 0\r\n\r\n".to_vec(),
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
    ]);
    let request = PreparedRequest::new(
        "put",
        &format!("{base}/x"),
        "Wed, 21 Oct 2015 07:28:00 GMT",
        Some(b"{}".to_vec()),
        &environment(loopback_exception()),
    )
    .expect("build");
    let mut response = request.perform(None).expect("perform");
    assert_eq!(response.code, 200);
    assert_eq!(response.body_with_limit(16).unwrap(), b"ok");

    let _ = heads.recv().expect("first");
    let second = heads.recv().expect("second");
    assert!(second.starts_with("GET /moved "), "{second}");
    assert!(second.contains("Content-Length: 0"), "{second}");
}

#[test]
fn loopback_is_refused_without_an_exception() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let request = get(&format!("http://127.0.0.1:{port}/x"), Vec::new()).expect("build");
    assert_eq!(
        request.perform(None).map(|response| response.code),
        Err(Error::PrivateNetworkAddress("127.0.0.1".into()))
    );
}

/// Signs with the verb and the names of what it covers, so a test can read them off the wire.
struct NamesSigner;

impl request::RequestSigning for NamesSigner {
    fn cavage(
        &self,
        covered: &[(String, String)],
        verb: &str,
        _url: &str,
    ) -> Result<String, String> {
        let names: Vec<&str> = covered.iter().map(|(key, _)| key.as_str()).collect();
        Ok(format!("verb={verb};headers={}", names.join(",")))
    }

    fn rfc9421(
        &self,
        _headers: &[(String, String)],
        verb: &str,
        _url: &str,
        components: &[&str],
    ) -> Result<request::Rfc9421Signature, String> {
        Ok(request::Rfc9421Signature {
            signature: format!("verb={verb}"),
            signature_input: format!("sig1=({})", components.join(" ")),
        })
    }
}

#[test]
fn a_signed_request_puts_the_signature_on_the_wire() {
    let (base, heads) = serve(vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()
    ]);
    let request = get(&format!("{base}/x"), loopback_exception()).expect("build");
    let sign: request::RequestSigner = std::sync::Arc::new(NamesSigner);
    let mut response = request.perform(Some(&sign)).expect("perform");
    assert_eq!(response.body_with_limit(16).unwrap(), b"ok");

    let head = heads.recv().expect("head");
    assert!(
        head.contains("Signature: verb=get;headers=Host,Date"),
        "{head}"
    );
}

#[test]
fn an_unsupported_scheme_never_opens_a_socket() {
    let request = PreparedRequest::new(
        "get",
        "ftp://example.com/x",
        "Wed, 21 Oct 2015 07:28:00 GMT",
        None,
        &environment(Vec::new()),
    )
    .expect("build");
    assert!(matches!(
        request.perform(None),
        Err(Error::Transport(TransportError::UnsupportedScheme(_)))
    ));
}

#[test]
fn a_hidden_service_is_blocked_before_construction_finishes() {
    assert_eq!(
        get("https://example.onion/x", Vec::new()).err(),
        Some(Error::HiddenServiceBlocked)
    );
    let _unused: Option<TcpStream> = None;
    assert!(request::is_hidden_service("example.onion"));
}

/// The header lines of a captured request head, without the request line.
fn header_lines(head: &str) -> Vec<(String, String)> {
    head.split("\r\n")
        .skip(1)
        .filter(|line| !line.is_empty())
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[test]
fn signed_requests_match_ruby_on_the_wire() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/request.json")).expect("fixture parses");
    let key = openssl::pkey::PKey::from_rsa(openssl::rsa::Rsa::generate(2048).unwrap()).unwrap();
    let sign = mastodon::app::lib::http_signature_draft::HttpSignatureDraft::new(
        key,
        "https://local.example/users/alice#main-key",
    )
    .into_request_signer();

    let unauthorized = b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_vec();
    let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec();
    for (name, verb, body, responses) in [
        ("get", "get", None, vec![unauthorized.clone(), ok.clone()]),
        (
            "post",
            "post",
            Some(br#"{"a":1}"#.to_vec()),
            vec![unauthorized.clone(), ok.clone()],
        ),
        ("get_accepted", "get", None, vec![ok.clone()]),
    ] {
        let (base, heads) = serve(responses);
        let mut request = PreparedRequest::new(
            verb,
            &format!("{base}/x"),
            "Wed, 21 Oct 2015 07:28:00 GMT",
            body,
            &environment(loopback_exception()),
        )
        .expect("build");
        request.add_headers("Accept", "application/activity+json");
        let response = request.perform(Some(&sign)).expect("perform");
        assert_eq!(response.code, 200, "{name}");

        let recorded = fixture["signature"][name].as_array().expect(name);
        let wire: Vec<Vec<(String, String)>> = recorded
            .iter()
            .map(|_| header_lines(&heads.recv().expect("head")))
            .collect();
        assert!(heads.try_recv().is_err(), "{name}: no further attempt");

        for (index, (attempt, expected)) in wire.iter().zip(recorded).enumerate() {
            // http.rb puts `Connection` among the request headers before the features sign;
            // the port writes it with `Content-Length` after all of them.
            let names: Vec<&str> = attempt
                .iter()
                .map(|(key, _)| key.as_str())
                .filter(|key| *key != "Connection" && *key != "Content-Length")
                .collect();
            let expected_names: Vec<&str> = expected["header_names"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap())
                .filter(|key| *key != "Connection")
                .collect();
            assert_eq!(names, expected_names, "{name}[{index}]: header names");

            let value = |header: &str| {
                attempt
                    .iter()
                    .find(|(key, _)| key == header)
                    .map(|(_, value)| value.clone())
            };
            let cavage_signed = value("Signature").map(|signature| {
                let start = signature.find("headers=\"").unwrap() + "headers=\"".len();
                let rest = &signature[start..];
                rest[..rest.find('"').unwrap()]
                    .split(' ')
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            });
            let rfc9421_components = value("signature-input").map(|input| {
                let start = input.find('(').unwrap() + 1;
                let end = input.find(')').unwrap();
                input[start..end]
                    .split(' ')
                    .map(|component| component.trim_matches('"').to_owned())
                    .collect::<Vec<_>>()
            });
            let recorded_list = |key: &str| {
                expected[key].as_array().map(|items| {
                    items
                        .iter()
                        .map(|item| item.as_str().unwrap().to_owned())
                        .collect::<Vec<_>>()
                })
            };
            assert_eq!(
                cavage_signed,
                recorded_list("cavage_signed"),
                "{name}[{index}]: draft-cavage headers"
            );
            assert_eq!(
                rfc9421_components,
                recorded_list("rfc9421_components"),
                "{name}[{index}]: RFC 9421 components"
            );
        }
    }
}
