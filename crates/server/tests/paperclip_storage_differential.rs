use std::path::Path;

use mastodon::config::paperclip::{AzureClient, S3Client, SwiftClient};
use mastodon::support::paperclip::storage::{azure, s3, swift};
use serde_json::Value;

fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/paperclip_storage.json");
    serde_json::from_slice(&std::fs::read(&path).expect("paperclip_storage.json")).expect("JSON")
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("row is missing {key}: {row}"))
}

const ACCESS_KEY_ID: &str = "AKIAIOSFODNN7EXAMPLE";
const SECRET_ACCESS_KEY: &str = "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY";

fn s3_client(row: &Value) -> S3Client {
    S3Client {
        region: text(row, "region").to_owned(),
        bucket: Some(text(row, "bucket").to_owned()),
        access_key_id: Some(ACCESS_KEY_ID.to_owned()),
        secret_access_key: Some(SECRET_ACCESS_KEY.to_owned()),
        permission: Some("public-read".to_owned()),
        endpoint: row
            .get("endpoint")
            .and_then(Value::as_str)
            .map(str::to_owned),
        force_path_style: row
            .get("force_path_style")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        multipart_threshold: 15 * 1024 * 1024,
        storage_class: None,
        open_timeout: 5,
        read_timeout: 5,
        retry_limit: 0,
        force_single_request: false,
        checksum_mode: false,
    }
}

#[test]
fn s3_presigned_urls_match_the_aws_sdk() {
    let fixture = fixture();
    let now = fixture["now"].as_i64().expect("now");
    let expires_in = fixture["expires_in"].as_i64().expect("expires_in");
    let rows = fixture["s3_presign"].as_array().expect("s3_presign");
    assert!(!rows.is_empty());

    for row in rows {
        let store = s3::Store::new(&s3_client(row)).expect("S3 store");
        let key = text(row, "key");
        let host = mastodon::support::paperclip::storage::http::Endpoint::parse(&format!(
            "{}/",
            store.endpoint
        ))
        .expect("endpoint")
        .host_header();
        let canonical_uri = if store.path_style {
            format!(
                "/{}/{}",
                s3::uri_escape(&store.bucket),
                s3::uri_path_escape(key)
            )
        } else {
            format!("/{}", s3::uri_path_escape(key))
        };
        let actual = s3::presigned_get(
            &store.credentials,
            &store.endpoint,
            &canonical_uri,
            &host,
            expires_in,
            now,
        );
        assert_eq!(
            actual,
            text(row, "presigned_url"),
            "row {}",
            text(row, "name")
        );
    }
}

#[test]
fn s3_authorization_headers_match_aws_sigv4() {
    let fixture = fixture();
    let now = fixture["now"].as_i64().expect("now");
    let rows = fixture["s3_sigv4"].as_array().expect("s3_sigv4");
    assert!(!rows.is_empty());

    for row in rows {
        let url = text(row, "url");
        let endpoint =
            mastodon::support::paperclip::storage::http::Endpoint::parse(url).expect("endpoint");
        let (path, query) = match endpoint.target.split_once('?') {
            Some((path, query)) => (path.to_owned(), query.to_owned()),
            None => (endpoint.target.clone(), String::new()),
        };

        let mut headers = vec![("Host".to_owned(), endpoint.host_header())];
        if let Some(map) = row["headers"].as_object() {
            for (name, value) in map {
                headers.push((name.clone(), value.as_str().unwrap_or_default().to_owned()));
            }
        }
        let credentials = s3::Credentials {
            access_key_id: ACCESS_KEY_ID.to_owned(),
            secret_access_key: SECRET_ACCESS_KEY.to_owned(),
            region: text(row, "region").to_owned(),
        };
        let body = text(row, "body").as_bytes().to_vec();
        let authorization = s3::sign_headers(
            &credentials,
            text(row, "method"),
            &path,
            &query,
            &mut headers,
            &body,
            now,
        );
        assert_eq!(
            authorization,
            text(row, "authorization"),
            "row {}",
            text(row, "name")
        );
        let content_sha256 = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("x-amz-content-sha256"))
            .map(|(_, value)| value.as_str())
            .expect("x-amz-content-sha256 is signed");
        assert_eq!(content_sha256, text(row, "content_sha256"));
    }
}

#[test]
fn azure_uris_match_the_azure_blob_gem() {
    let fixture = fixture();
    let rows = fixture["azure"].as_array().expect("azure");
    assert!(!rows.is_empty());

    for row in rows {
        let store = azure::Store::new(&AzureClient {
            account_name: Some(text(row, "account_name").to_owned()),
            access_key: Some(text(row, "access_key").to_owned()),
            container: Some(text(row, "container").to_owned()),
        })
        .expect("Azure store");
        let key = text(row, "key");
        assert_eq!(store.generate_uri(key), text(row, "generate_uri"));
        assert_eq!(
            store.signed_uri(key, "r", text(row, "expiry")),
            text(row, "signed_uri")
        );
    }
}

fn swift_client(row: &Value) -> SwiftClient {
    SwiftClient {
        username: None,
        project_id: None,
        tenant: None,
        password: None,
        auth_url: None,
        domain_name: "default".to_owned(),
        region: None,
        temp_url_key: Some(text(row, "temp_url_key").to_owned()),
        container: Some(text(row, "container").to_owned()),
        object_url: None,
    }
}

#[test]
fn swift_public_and_temp_urls_match_fog_openstack() {
    let fixture = fixture();
    let rows = fixture["swift"].as_array().expect("swift");
    assert!(!rows.is_empty());

    for row in rows {
        let store = swift::Store::new(&swift_client(row)).expect("Swift store");
        let management_url = text(row, "management_url");
        store.pin_session(management_url, "token-placeholder");

        let key = text(row, "key");
        assert_eq!(
            store.public_url(key).expect("public_url"),
            text(row, "file_public_url")
        );

        let expires = row["expires"].as_i64().expect("expires");
        let actual = store
            .expiring_url(
                key,
                mastodon::support::paperclip::storage::Expires::At(expires),
            )
            .expect("expiring_url");
        let expected = text(row, "temp_url");
        let endpoint = mastodon::support::paperclip::storage::http::Endpoint::parse(management_url)
            .expect("endpoint");
        let scheme_default = if endpoint.tls { 443 } else { 80 };
        if endpoint.port == scheme_default {
            assert_eq!(actual, expected, "row {management_url} {key}");
        } else {
            assert_ne!(actual, expected, "the deviation must be observable");
            assert_eq!(
                actual.replacen(
                    &format!(":{}", endpoint.port),
                    &format!(":{scheme_default}"),
                    1
                ),
                expected,
                "only the PORT may differ"
            );
        }
    }
}

#[test]
fn fog_escape_matches_including_its_range_quirk() {
    let fixture = fixture();
    let rows = fixture["swift_escape"].as_array().expect("swift_escape");
    assert!(!rows.is_empty());
    let mut saw_dash_quirk = false;

    for row in rows {
        let input = text(row, "input");
        assert_eq!(swift::escape(input, ""), text(row, "escaped"), "{input:?}");
        assert_eq!(
            swift::escape(input, "/"),
            text(row, "escaped_keep_slash"),
            "{input:?}"
        );
        if input.contains('-') && text(row, "escaped_keep_slash").contains("%2D") {
            saw_dash_quirk = true;
        }
    }
    assert!(saw_dash_quirk, "no row exercises the `-` range quirk");
}

#[test]
fn the_percent_d_fog_shard_is_stable_here_and_unstable_upstream() {
    let fixture = fixture();
    let rows = fixture["fog_percent_d"].as_array().expect("fog_percent_d");
    assert!(!rows.is_empty());

    let mut buckets = std::collections::BTreeSet::new();
    for row in rows {
        let key = text(row, "key");
        let shards: Vec<i64> = row["shards_by_seed"]
            .as_array()
            .expect("shards_by_seed")
            .iter()
            .map(|value| value.as_i64().expect("i64"))
            .collect();
        assert!(shards.len() >= 2);
        assert!(
            shards
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                > 1,
            "upstream is reproducible for {key}; the deviation no longer exists"
        );

        let host = "https://cdn%d.example";
        let first = swift::dynamic_fog_host(host, key);
        for _ in 0..4 {
            assert_eq!(swift::dynamic_fog_host(host, key), first);
        }
        let shard: u32 = first
            .trim_start_matches("https://cdn")
            .trim_end_matches(".example")
            .parse()
            .expect("shard index");
        assert!(shard < 4, "{key} landed outside the four buckets");
        buckets.insert(shard);
    }
    assert!(
        buckets.len() > 1,
        "every key landed in one bucket; the shard is not distributing"
    );
}

#[test]
fn the_downloaded_filename_matches_the_adapter() {
    use mastodon::support::paperclip::io_adapters::{truncated_filename, ResponseWithLimit};

    let fixture = fixture();
    let rows = fixture["truncated_filename"]
        .as_array()
        .expect("truncated_filename");
    assert!(!rows.is_empty());

    let mut saw_directory_drop = false;
    let mut saw_multibyte_cut = false;
    for row in rows {
        let disposition = row["content_disposition"].as_str();
        let uri_path = text(row, "uri_path");
        let expected = text(row, "filename");
        let actual = truncated_filename(&ResponseWithLimit {
            body: b"",
            limit: 1,
            content_disposition: disposition,
            uri_path,
            content_length: Some(0),
        });
        assert_eq!(actual, expected, "{disposition:?} {uri_path:?}");

        if disposition.is_some_and(|value| value.contains("etc/passwd")) && expected == "passwd" {
            saw_directory_drop = true;
        }
        if expected.chars().count() != expected.len() && expected.chars().count() <= 24 {
            saw_multibyte_cut = true;
        }
    }
    assert!(
        saw_directory_drop,
        "no row shows File.basename dropping a directory"
    );
    assert!(
        saw_multibyte_cut,
        "no row is multibyte, so the char/byte cut is untested"
    );
}
