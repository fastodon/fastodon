use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

use mastodon::app::lib::request::{Environment, Transport};
use mastodon::models::concerns::remotable::{self, Error, Outcome, Skip};
use mastodon::vendor::cidr::Cidr;

const DATE: &str = "Wed, 21 Oct 2015 07:28:00 GMT";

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
            drop(socket);
        }
    });

    (format!("http://127.0.0.1:{port}"), rx)
}

fn body_response(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{headers}\r\n{body}",
        body.len()
    )
}

fn environment(exceptions: Vec<Cidr>) -> Environment {
    Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions,
    }
}

fn loopback() -> Vec<Cidr> {
    vec![Cidr::parse("127.0.0.0/8").expect("cidr")]
}

async fn download(
    url: &str,
    limit: usize,
    suppress_errors: bool,
    exceptions: Vec<Cidr>,
) -> Outcome {
    remotable::download(
        Some(url),
        limit,
        suppress_errors,
        remotable::Fetch {
            date: DATE,
            environment: &environment(exceptions),
            signer: None,
        },
    )
    .await
}

#[tokio::test]
async fn a_successful_download_is_named_from_the_url_and_staged() {
    let (base, requests) = serve(vec![body_response(
        "200 OK",
        "Content-Type: image/png\r\n",
        "PNGDATA",
    )]);
    let outcome = download(&format!("{base}/emoji/blobcat.png"), 1024, true, loopback()).await;
    let staged = outcome.staged().expect("downloaded");
    assert_eq!(staged.original_filename, "blobcat.png");
    assert_eq!(staged.size, 7);
    assert_eq!(staged.bytes, b"PNGDATA");
    assert_eq!(staged.content_type, None);
    assert!(!outcome.clears_existing());

    let head = requests.recv().expect("request");
    assert!(head.starts_with("GET /emoji/blobcat.png HTTP/1.1"));
}

#[tokio::test]
async fn a_content_disposition_names_the_file_over_the_url() {
    let (base, _requests) = serve(vec![body_response(
        "200 OK",
        "Content-Disposition: attachment; filename=\"real-name.png\"\r\n",
        "X",
    )]);
    let outcome = download(&format!("{base}/x.bin"), 1024, true, loopback()).await;
    assert_eq!(outcome.staged().unwrap().original_filename, "real-name.png");
}

#[tokio::test]
async fn the_filename_comes_from_the_final_url_after_a_redirect() {
    let (base, _requests) = serve(vec![
        "HTTP/1.1 302 Found\r\nLocation: /final/name.png\r\nContent-Length: 0\r\n\r\n".to_owned(),
        body_response("200 OK", "", "AFTER"),
    ]);
    let outcome = download(&format!("{base}/first/other.gif"), 1024, true, loopback()).await;
    let staged = outcome.staged().expect("downloaded");
    assert_eq!(staged.original_filename, "name.png");
    assert_eq!(staged.bytes, b"AFTER");
}

#[tokio::test]
async fn a_non_2xx_is_a_first_clause_failure_that_clears_and_can_re_raise() {
    let (base, _requests) = serve(vec![body_response("404 Not Found", "", "nope")]);
    let outcome = download(&format!("{base}/gone.png"), 1024, true, loopback()).await;
    assert!(matches!(
        outcome,
        Outcome::Rescued(Error::UnexpectedStatus(404))
    ));
    assert!(outcome.clears_existing());

    let (base, _requests) = serve(vec![body_response("404 Not Found", "", "nope")]);
    let outcome = download(&format!("{base}/gone.png"), 1024, false, loopback()).await;
    assert!(matches!(
        outcome,
        Outcome::Raised(Error::UnexpectedStatus(404))
    ));
    assert!(outcome.clears_existing());

    let (base, _requests) = serve(vec![
        "HTTP/1.1 302 Found\r\nContent-Length: 0\r\n\r\n".to_owned()
    ]);
    let outcome = download(&format!("{base}/x.png"), 1024, true, loopback()).await;
    assert!(
        matches!(outcome, Outcome::Rescued(Error::Request(_))),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn the_limit_is_enforced_on_the_declared_length_and_on_the_body() {
    let (base, _requests) = serve(vec![body_response("200 OK", "", "0123456789")]);
    let outcome = download(&format!("{base}/big.png"), 4, true, loopback()).await;
    match &outcome {
        Outcome::Rescued(Error::Validation(message)) => {
            assert!(message.contains("exceeds limit of 4"), "{message}");
        }
        other => panic!("expected a validation failure, got {other:?}"),
    }
    let (base, _requests) = serve(vec![body_response("200 OK", "", "0123456789")]);
    let outcome = download(&format!("{base}/big.png"), 4, false, loopback()).await;
    assert!(
        matches!(outcome, Outcome::Rescued(Error::Validation(_))),
        "{outcome:?}"
    );

    let (base, _requests) = serve(vec![body_response("200 OK", "", "1234")]);
    let outcome = download(&format!("{base}/exact.png"), 4, true, loopback()).await;
    assert_eq!(outcome.staged().expect("downloaded").bytes, b"1234");
}

#[tokio::test]
async fn the_ssrf_refusal_lands_in_the_clause_that_cannot_re_raise() {
    let (base, _requests) = serve(vec![body_response("200 OK", "", "X")]);
    let outcome = download(&format!("{base}/x.png"), 1024, false, Vec::new()).await;
    match &outcome {
        Outcome::Rescued(Error::Validation(message)) => {
            assert!(message.contains("Private network address"), "{message}");
        }
        other => panic!("expected a suppressed host-validation failure, got {other:?}"),
    }
    assert!(outcome.clears_existing());
}

#[tokio::test]
async fn the_gate_makes_no_request_at_all() {
    for (url, expected) in [
        ("ftp://example.com/x.png", Skip::UnsupportedScheme),
        ("   ", Skip::BlankUrl),
        ("https:///x.png", Skip::BlankHost),
    ] {
        match download(url, 1024, false, loopback()).await {
            Outcome::Skipped(skip) => assert_eq!(skip, expected, "{url}"),
            other => panic!("{url}: expected a skip, got {other:?}"),
        }
    }
}
