use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

use mastodon::config::paperclip::{AzureClient, S3Client, SwiftClient};
use mastodon::support::paperclip::storage::{azure, s3, swift, Backend};

#[derive(Debug, Clone)]
struct Seen {
    head: String,
    body: Vec<u8>,
}

impl Seen {
    fn request_line(&self) -> &str {
        self.head.lines().next().unwrap_or_default()
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

fn serve(responses: Vec<(u16, &'static str, Vec<u8>)>) -> (String, mpsc::Receiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        for (status, reason, body) in responses {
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
            let head = String::from_utf8_lossy(&head).into_owned();
            let length: usize = head
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().ok())?
                })
                .unwrap_or(0);
            let mut request_body = vec![0u8; length];
            if length > 0 {
                let _ = socket.read_exact(&mut request_body);
            }
            let _ = tx.send(Seen {
                head,
                body: request_body,
            });

            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nETag: \"abc\"\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.write_all(&body);
            let _ = socket.flush();
            drop(socket);
        }
    });

    (format!("http://127.0.0.1:{port}"), rx)
}

const KEY: &str = "custom_emojis/images/000/000/001/original/x.png";

fn s3_backend(endpoint: &str) -> Backend {
    Backend::S3(
        s3::Store::new(&S3Client {
            region: "us-east-1".to_owned(),
            bucket: Some("mastodata".to_owned()),
            access_key_id: Some("AKIAIOSFODNN7EXAMPLE".to_owned()),
            secret_access_key: Some("wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".to_owned()),
            permission: Some("public-read".to_owned()),
            endpoint: Some(endpoint.to_owned()),
            force_path_style: true,
            multipart_threshold: 15 * 1024 * 1024,
            storage_class: Some("STANDARD_IA".to_owned()),
            open_timeout: 5,
            read_timeout: 5,
            retry_limit: 0,
            force_single_request: false,
            checksum_mode: false,
        })
        .expect("S3 store"),
    )
}

#[tokio::test]
async fn s3_put_sends_the_signed_request_the_initializer_configured() {
    let (endpoint, requests) = serve(vec![(200, "OK", Vec::new())]);
    let backend = s3_backend(&endpoint);

    backend
        .put(KEY, b"payload bytes".to_vec(), Some("image/png"))
        .await
        .expect("put");

    let seen = requests.recv().expect("request");
    assert_eq!(
        seen.request_line(),
        format!("PUT /mastodata/{KEY} HTTP/1.1")
    );
    assert_eq!(seen.body, b"payload bytes");
    assert_eq!(
        seen.header("Cache-Control"),
        Some("public, max-age=315576000, immutable")
    );
    assert_eq!(seen.header("Content-Type"), Some("image/png"));
    assert_eq!(seen.header("X-Amz-Acl"), Some("public-read"));
    assert_eq!(seen.header("X-Amz-Storage-Class"), Some("STANDARD_IA"));
    assert_eq!(
        seen.header("X-Amz-Content-Sha256"),
        Some("5043c48a936e796a7d6d31fdebb464e52df0e5d2a855e167ea694015ba1641e7")
    );
    let authorization = seen.header("Authorization").expect("Authorization");
    assert!(authorization.starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/"));
    let signed = authorization
        .split("SignedHeaders=")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .expect("SignedHeaders");
    for name in signed.split(';') {
        assert!(
            seen.header(name).is_some(),
            "{name} is signed but was not sent"
        );
    }
}

#[tokio::test]
async fn s3_reports_a_service_refusal_rather_than_claiming_success() {
    let (endpoint, _requests) = serve(vec![(403, "Forbidden", b"<Error/>".to_vec())]);
    let backend = s3_backend(&endpoint);
    let error = backend
        .put(KEY, b"x".to_vec(), Some("image/png"))
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            mastodon::support::paperclip::storage::Error::Service { status: 403, .. }
        ),
        "{error:?}"
    );
}

#[test]
fn s3_exists_and_move_use_head_copy_then_delete_and_reject_embedded_errors() {
    let destination = "custom_emojis/images/000/000/001/original/moved.png";
    let (endpoint, requests) = serve(vec![
        (200, "OK", Vec::new()),
        (404, "Not Found", Vec::new()),
        (200, "OK", b"<CopyObjectResult/>".to_vec()),
        (204, "No Content", Vec::new()),
    ]);
    let Backend::S3(store) = s3_backend(&endpoint) else {
        unreachable!()
    };

    assert!(store.exists(KEY).expect("existing object"));
    assert!(!store.exists("missing.png").expect("missing object"));
    store.move_object(KEY, destination).expect("move object");

    assert_eq!(
        requests.recv().unwrap().request_line(),
        format!("HEAD /mastodata/{KEY} HTTP/1.1")
    );
    assert_eq!(
        requests.recv().unwrap().request_line(),
        "HEAD /mastodata/missing.png HTTP/1.1"
    );
    let copy = requests.recv().unwrap();
    assert_eq!(
        copy.request_line(),
        format!("PUT /mastodata/{destination} HTTP/1.1")
    );
    let copy_source = format!("/mastodata/{KEY}");
    assert_eq!(copy.header("X-Amz-Copy-Source"), Some(copy_source.as_str()));
    assert_eq!(copy.header("X-Amz-Acl"), Some("public-read"));
    assert_eq!(
        requests.recv().unwrap().request_line(),
        format!("DELETE /mastodata/{KEY} HTTP/1.1")
    );

    let (endpoint, requests) = serve(vec![(
        200,
        "OK",
        b"<Error><Code>SlowDown</Code></Error>".to_vec(),
    )]);
    let Backend::S3(store) = s3_backend(&endpoint) else {
        unreachable!()
    };
    let error = store.move_object(KEY, destination).unwrap_err();
    assert!(matches!(
        error,
        mastodon::support::paperclip::storage::Error::Service { status: 200, .. }
    ));
    assert!(requests.recv().unwrap().request_line().starts_with("PUT "));
    assert!(requests.recv().is_err());
}

#[tokio::test]
async fn s3_copy_to_local_file_is_false_on_refusal_and_writes_on_success() {
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("out.bin");

    let (endpoint, requests) = serve(vec![(200, "OK", b"the object".to_vec())]);
    let backend = s3_backend(&endpoint);
    assert!(backend
        .copy_to_local_file(KEY, &destination)
        .await
        .expect("copy"));
    assert_eq!(std::fs::read(&destination).unwrap(), b"the object");
    let seen = requests.recv().expect("request");
    assert_eq!(seen.header("X-Amz-Checksum-Mode"), Some("DISABLED"));

    let (endpoint, _requests) = serve(vec![(404, "Not Found", b"<Error/>".to_vec())]);
    let backend = s3_backend(&endpoint);
    assert!(!backend
        .copy_to_local_file(KEY, &destination)
        .await
        .expect("a service refusal is false, not an error"));
}

#[test]
fn s3_list_objects_sends_pagination_filters_and_decodes_the_result() {
    let response = b"<ListBucketResult><Contents><Key>prefix/a&amp;b.png</Key><Size>1536</Size></Contents><Contents><Key>prefix/c.png</Key><Size>7</Size></Contents></ListBucketResult>".to_vec();
    let (endpoint, requests) = serve(vec![(200, "OK", response)]);
    let Backend::S3(store) = s3_backend(&endpoint) else {
        unreachable!()
    };

    let objects = store
        .list_objects(Some("before key"), Some("prefix/"), 2_000)
        .expect("object listing");

    assert_eq!(objects.len(), 2);
    assert_eq!(objects[0].key, "prefix/a&b.png");
    assert_eq!(objects[0].size, 1536);
    assert_eq!(objects[1].key, "prefix/c.png");
    let request = requests.recv().expect("request");
    assert_eq!(
        request.request_line(),
        "GET /mastodata/?list-type=2&max-keys=1000&prefix=prefix%2F&start-after=before%20key HTTP/1.1"
    );
}

#[tokio::test]
async fn s3_retries_a_slow_down_up_to_the_configured_limit() {
    let (endpoint, requests) = serve(vec![
        (503, "Slow Down", b"<Error/>".to_vec()),
        (503, "Slow Down", b"<Error/>".to_vec()),
        (200, "OK", Vec::new()),
    ]);
    let Backend::S3(mut store) = s3_backend(&endpoint) else {
        unreachable!()
    };
    store.retry_limit = 2;
    Backend::S3(store)
        .put(KEY, b"x".to_vec(), None)
        .await
        .expect("put after retries");
    for _ in 0..3 {
        assert!(requests.recv().is_ok(), "every attempt reached the service");
    }
}

#[tokio::test]
async fn swift_put_and_delete_carry_the_auth_token_and_the_cache_control() {
    let (endpoint, requests) = serve(vec![
        (201, "Created", Vec::new()),
        (204, "No Content", Vec::new()),
    ]);
    let store = swift::Store::new(&SwiftClient {
        username: None,
        project_id: None,
        tenant: None,
        password: None,
        auth_url: None,
        domain_name: "default".to_owned(),
        region: None,
        temp_url_key: Some("a-swift-temp-url-key".to_owned()),
        container: Some("mastodon-media".to_owned()),
        object_url: None,
    })
    .expect("Swift store");
    store.pin_session(&format!("{endpoint}/v1/AUTH_abc"), "the-token");
    let backend = Backend::Swift(store);

    backend
        .put(KEY, b"swift bytes".to_vec(), Some("image/png"))
        .await
        .expect("put");
    let seen = requests.recv().expect("request");
    assert_eq!(
        seen.request_line(),
        format!("PUT /v1/AUTH_abc/mastodon-media/{KEY} HTTP/1.1")
    );
    assert_eq!(seen.header("X-Auth-Token"), Some("the-token"));
    assert_eq!(
        seen.header("Cache-Control"),
        Some("public, max-age=315576000, immutable")
    );
    assert_eq!(seen.body, b"swift bytes");

    backend.delete(KEY).await.expect("delete");
    let seen = requests.recv().expect("request");
    assert!(seen.request_line().starts_with("DELETE /v1/AUTH_abc/"));
}

#[tokio::test]
async fn azure_put_signs_with_shared_key_and_names_the_block_blob() {
    let (endpoint, requests) = serve(vec![(201, "Created", Vec::new())]);
    let mut store = azure::Store::new(&AzureClient {
        account_name: Some("mastodonmedia".to_owned()),
        access_key: Some("MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=".to_owned()),
        container: Some("media".to_owned()),
    })
    .expect("Azure store");
    store.host = endpoint;
    let backend = Backend::Azure(store);

    backend
        .put(KEY, b"azure bytes".to_vec(), Some("image/png"))
        .await
        .expect("put");
    let seen = requests.recv().expect("request");
    assert_eq!(seen.request_line(), format!("PUT /media/{KEY} HTTP/1.1"));
    assert_eq!(seen.header("x-ms-blob-type"), Some("BlockBlob"));
    assert_eq!(seen.header("x-ms-version"), Some(azure::API_VERSION));
    assert!(seen
        .header("Authorization")
        .expect("Authorization")
        .starts_with("SharedKey mastodonmedia:"));
    assert_eq!(seen.body, b"azure bytes");
}
