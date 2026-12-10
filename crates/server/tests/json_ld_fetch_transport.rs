use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

use mastodon::app::helpers::json_ld_helper::{
    collection_items, fetch_resource, fetch_resource_without_id_validation, FetchError,
    RaiseOnError,
};
use mastodon::app::lib::request::{Environment, Transport};
use mastodon::vendor::cidr::Cidr;
use serde_json::{json, Value};

const DATE: &str = "Wed, 21 Oct 2015 07:28:00 GMT";
const LIMIT: usize = 1024 * 1024;

fn serve(responses: Vec<String>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for response in responses {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&head).into_owned());
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), rx)
}

fn respond(status: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn activity(body: &Value) -> String {
    respond("200 OK", "application/activity+json", &body.to_string())
}

fn environment() -> Environment {
    Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions: vec![Cidr::parse("127.0.0.0/8").expect("cidr")],
    }
}

async fn fetch_one(uri: &str, raise: RaiseOnError) -> Result<Option<Value>, FetchError> {
    fetch_resource_without_id_validation(uri, raise, DATE, &environment(), None, LIMIT).await
}

#[tokio::test]
async fn the_accept_header_names_both_activitypub_types() {
    let (base, requests) = serve(vec![activity(&json!({ "id": "x" }))]);
    let _ = fetch_one(&format!("{base}/actor"), RaiseOnError::None).await;
    let head = requests.recv().expect("request");
    assert!(
        head.contains("Accept: application/activity+json, application/ld+json"),
        "{head}"
    );
}

#[tokio::test]
async fn only_an_activitypub_content_type_is_parsed() {
    let document = json!({ "id": "https://a.example/1", "type": "Note" });

    for (content_type, expected) in [
        ("application/activity+json", true),
        (
            "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
            true,
        ),
        ("application/ld+json", false),
        (
            "application/ld+json; profile=\"https://example.com/other\"",
            false,
        ),
        ("text/html", false),
        ("application/json", false),
    ] {
        let (base, _requests) = serve(vec![respond("200 OK", content_type, &document.to_string())]);
        let fetched = fetch_one(&format!("{base}/1"), RaiseOnError::None)
            .await
            .expect("no error");
        assert_eq!(fetched.is_some(), expected, "{content_type}");
    }
}

#[tokio::test]
async fn raise_on_error_distinguishes_permanent_from_salvageable_failures() {
    for status in ["404 Not Found", "500 Server Error", "401 Unauthorized"] {
        let (base, _requests) = serve(vec![respond(status, "text/plain", "no")]);
        assert_eq!(
            fetch_one(&format!("{base}/1"), RaiseOnError::None).await,
            Ok(None),
            "{status}"
        );
    }

    let (base, _requests) = serve(vec![respond("404 Not Found", "text/plain", "no")]);
    assert_eq!(
        fetch_one(&format!("{base}/1"), RaiseOnError::All).await,
        Err(FetchError::UnexpectedResponse(404))
    );

    let (base, _requests) = serve(vec![respond("404 Not Found", "text/plain", "no")]);
    assert_eq!(
        fetch_one(&format!("{base}/1"), RaiseOnError::Temporary).await,
        Ok(None)
    );
    for (status, code) in [
        ("500 Server Error", 500),
        ("401 Unauthorized", 401),
        ("429 Too Many", 429),
    ] {
        let (base, _requests) = serve(vec![respond(status, "text/plain", "no")]);
        assert_eq!(
            fetch_one(&format!("{base}/1"), RaiseOnError::Temporary).await,
            Err(FetchError::UnexpectedResponse(code)),
            "{status}"
        );
    }
}

#[tokio::test]
async fn a_document_served_under_the_wrong_id_is_refused() {
    let (base, _requests) = serve(vec![activity(
        &json!({ "id": "https://elsewhere.example/1", "type": "Note" }),
    )]);
    let fetched = fetch_resource(
        &format!("{base}/note"),
        false,
        RaiseOnError::None,
        DATE,
        &environment(),
        None,
        LIMIT,
    )
    .await
    .expect("no error");
    assert_eq!(fetched, None);
}

#[tokio::test]
async fn a_matching_id_is_accepted() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let canonical = format!("http://127.0.0.1:{port}/note");
    let body = json!({ "id": canonical, "type": "Note" }).to_string();
    thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let _ =
                socket.write_all(respond("200 OK", "application/activity+json", &body).as_bytes());
            let _ = socket.flush();
        }
    });

    let fetched = fetch_resource(
        &canonical,
        true,
        RaiseOnError::None,
        DATE,
        &environment(),
        None,
        LIMIT,
    )
    .await
    .expect("no error")
    .expect("a document");
    assert_eq!(fetched["id"], Value::String(canonical));
}

#[tokio::test]
async fn a_known_id_is_not_followed_through_a_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let requested = format!("http://127.0.0.1:{port}/note");
    let moved = format!("http://127.0.0.1:{port}/moved");
    let redirect =
        format!("HTTP/1.1 301 Moved Permanently\r\nLocation: {moved}\r\nContent-Length: 0\r\n\r\n");
    let document = activity(&json!({ "id": requested, "type": "Note" }));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for response in [redirect, document] {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&head).into_owned());
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.flush();
        }
    });

    let fetched = fetch_resource(
        &requested,
        false,
        RaiseOnError::None,
        DATE,
        &environment(),
        None,
        LIMIT,
    )
    .await
    .expect("no error");

    assert_eq!(fetched, None);
    assert!(rx.recv().expect("one request").starts_with("GET /note "));
    assert!(rx.try_recv().is_err(), "the redirect was followed");
}

#[tokio::test]
async fn collection_paging_stops_at_the_caps_and_the_reference_host() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    let pages = vec![
        json!({
            "type": "OrderedCollectionPage",
            "orderedItems": ["a", "b"],
            "next": format!("{base}/page2"),
        }),
        json!({
            "type": "OrderedCollectionPage",
            "orderedItems": ["c"],
            "next": "https://elsewhere.example/page3",
        }),
    ];
    thread::spawn(move || {
        for page in pages {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let _ = socket.write_all(
                respond("200 OK", "application/activity+json", &page.to_string()).as_bytes(),
            );
            let _ = socket.flush();
        }
    });

    let start = Value::String(format!("{base}/page1"));
    let reference = format!("{base}/actor");
    let (items, pages_fetched) = collection_items(
        &start,
        Some(5),
        None,
        Some(&reference),
        DATE,
        &environment(),
        None,
    )
    .await
    .expect("no error")
    .expect("a collection");
    assert_eq!(pages_fetched, 2);
    assert_eq!(
        items,
        vec![
            Value::String("a".into()),
            Value::String("b".into()),
            Value::String("c".into())
        ]
    );
}

#[tokio::test]
async fn an_already_fetched_collection_is_not_re_requested() {
    let collection = json!({
        "type": "Collection",
        "items": ["x"],
    });
    let (items, pages) =
        collection_items(&collection, Some(1), None, None, DATE, &environment(), None)
            .await
            .expect("no error")
            .expect("a collection");
    assert_eq!(pages, 1);
    assert_eq!(items, vec![Value::String("x".into())]);
}
