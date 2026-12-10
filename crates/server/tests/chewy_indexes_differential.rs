use std::sync::mpsc;

use chrono::NaiveDate;
use mastodon::app::chewy::concerns::datetime_clamping_concern;
use mastodon::app::chewy::{Index, Preset};
use mastodon::app::services::{account_search_service, tag_search_service};
use mastodon::config::chewy::Elasticsearch;
use mastodon::models::tag::SearchOptions;
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/chewy_indexes.json")).expect("fixture")
}

#[test]
fn index_settings_mappings_and_names_match_rails() {
    let document = document();
    for case in document["cases"].as_array().unwrap() {
        let preset = Preset::resolve(case["preset"].as_str());
        for index in Index::ALL {
            let expected = &case["indexes"][index.base_name()];
            assert_eq!(index.class_name(), expected["class_name"].as_str().unwrap());
            assert_eq!(index.base_name(), expected["index_name"].as_str().unwrap());
            assert_eq!(index.settings(preset), expected["settings"]);
            assert_eq!(index.mappings(), expected["mappings"]);
        }
    }

    assert_eq!(
        Index::SCHEDULED
            .iter()
            .map(|index| index.class_name())
            .collect::<Vec<_>>(),
        document["scheduled"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>()
    );
}

#[test]
fn datetime_clamping_matches_rails() {
    let expected = &document()["datetime"];
    assert_eq!(
        datetime_clamping_concern::iso8601(datetime_clamping_concern::minimum()),
        expected["minimum"].as_str().unwrap()
    );
    assert_eq!(
        datetime_clamping_concern::iso8601(datetime_clamping_concern::maximum()),
        expected["maximum"].as_str().unwrap()
    );
    for (datetime, key) in [
        (
            NaiveDate::from_ymd_opt(-1, 12, 31)
                .unwrap()
                .and_hms_opt(23, 59, 59)
                .unwrap(),
            "below",
        ),
        (
            NaiveDate::from_ymd_opt(2025, 4, 3)
                .unwrap()
                .and_hms_opt(2, 1, 0)
                .unwrap(),
            "inside",
        ),
        (
            NaiveDate::from_ymd_opt(10_000, 1, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
            "above",
        ),
    ] {
        assert_eq!(
            datetime_clamping_concern::iso8601(datetime),
            expected[key].as_str().unwrap()
        );
    }
}

#[test]
fn account_and_tag_search_requests_match_chewy_rendering() {
    let fixture = document();
    let expected = &fixture["search_requests"];
    let mut options = account_search_service::Options {
        limit: 5,
        offset: 2,
        ..Default::default()
    };
    assert_eq!(
        account_search_service::elasticsearch_request_body("alice", false, Vec::new(), &options, 5,),
        expected["account_autocomplete"]
    );
    options.use_searchable_text = true;
    assert_eq!(
        account_search_service::elasticsearch_request_body("alice", false, Vec::new(), &options, 5,),
        expected["account_full"]
    );
    assert_eq!(
        tag_search_service::elasticsearch_request_body(
            "rust",
            5,
            2,
            SearchOptions {
                exclude_unlistable: true,
                exclude_unreviewed: true,
            },
        ),
        expected["tag_reviewed"]
    );
}

fn search_server(count: usize) -> (Elasticsearch, mpsc::Receiver<String>) {
    let (port, rx) =
        crate::support::elasticsearch::request_server(vec![b"{\"acknowledged\":true}"; count]);
    (
        Elasticsearch {
            enabled: true,
            host: "http://127.0.0.1".to_owned(),
            port,
            prefix: Some("tenant".to_owned()),
            preset: Preset::SmallCluster,
            ..Elasticsearch::default()
        },
        rx,
    )
}

fn bulk_server(response: &'static [u8]) -> Elasticsearch {
    let (port, _) = crate::support::elasticsearch::request_server(vec![response]);
    Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        ..Elasticsearch::default()
    }
}

#[tokio::test]
async fn import_lifecycle_transport_matches_chewy() {
    let (port, requests) = crate::support::elasticsearch::request_server(vec![
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
        br#"{"_scroll_id":"first","hits":{"hits":[{"_id":"7"},{"_id":"9"}]}}"#,
        br#"{"_scroll_id":"second","hits":{"hits":[]}}"#,
        br#"{"succeeded":true}"#,
    ]);
    let elasticsearch = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        prefix: Some("tenant".to_owned()),
        ..Elasticsearch::default()
    };

    mastodon::app::chewy::importer::optimize_for_import(&elasticsearch, Index::Accounts)
        .await
        .unwrap();
    mastodon::app::chewy::importer::optimize_for_search(&elasticsearch, Index::Accounts)
        .await
        .unwrap();
    assert_eq!(
        elasticsearch
            .scroll_ids(Index::Accounts, 500)
            .await
            .unwrap(),
        vec![vec!["7".to_owned(), "9".to_owned()]]
    );

    let requests = (0..5).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    assert!(requests[0].starts_with("PUT /tenant_accounts/_settings HTTP/1.1\r\n"));
    assert!(requests[0].ends_with("{\"index\":{\"refresh_interval\":-1}}"));
    assert!(requests[1].ends_with("{\"index\":{\"refresh_interval\":\"30s\"}}"));
    assert!(requests[2].starts_with("POST /tenant_accounts/_search?scroll=1m HTTP/1.1\r\n"));
    let initial: Value =
        serde_json::from_str(requests[2].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(initial["size"], 500);
    assert_eq!(initial["sort"], serde_json::json!(["_doc"]));
    assert!(requests[3].ends_with("{\"scroll\":\"1m\",\"scroll_id\":\"first\"}"));
    assert!(requests[4].starts_with("DELETE /_search/scroll HTTP/1.1\r\n"));
    assert!(requests[4].ends_with("{\"scroll_id\":[\"second\"]}"));
}

#[tokio::test]
async fn malformed_scroll_response_still_clears_search_context() {
    let (port, requests) = crate::support::elasticsearch::request_server(vec![
        br#"{"_scroll_id":"first","hits":{}}"#,
        br#"{"succeeded":true}"#,
    ]);
    let elasticsearch = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        ..Elasticsearch::default()
    };

    assert!(matches!(
        elasticsearch.scroll_ids(Index::Accounts, 100).await,
        Err(mastodon::config::chewy::Error::MissingHits)
    ));
    let requests = (0..2).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    assert!(requests[1].starts_with("DELETE /_search/scroll HTTP/1.1\r\n"));
    assert!(requests[1].ends_with("{\"scroll_id\":[\"first\"]}"));
}

#[tokio::test]
async fn write_transport_uses_chewys_index_operations() {
    let (elasticsearch, requests) = search_server(7);
    elasticsearch.create_index(Index::Accounts).await.unwrap();
    elasticsearch
        .update_specification(Index::Accounts)
        .await
        .unwrap();
    elasticsearch
        .delete_by_query(
            Index::PublicStatuses,
            &serde_json::json!({ "term": { "account_id": 9 } }),
        )
        .await
        .unwrap();
    elasticsearch
        .bulk(&[
            serde_json::json!({ "index": { "_index": "tenant_accounts", "_id": 9 } }),
            serde_json::json!({ "id": 9 }),
        ])
        .await
        .unwrap();

    let requests = (0..7).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    for (request, method, path) in [
        (&requests[0], "PUT", "/tenant_accounts"),
        (&requests[1], "POST", "/tenant_accounts/_close"),
        (&requests[2], "PUT", "/tenant_accounts/_settings"),
        (&requests[3], "PUT", "/tenant_accounts/_mapping"),
        (&requests[4], "POST", "/tenant_accounts/_open"),
        (
            &requests[5],
            "POST",
            "/tenant_public_statuses/_delete_by_query",
        ),
        (&requests[6], "POST", "/_bulk"),
    ] {
        assert!(request.starts_with(&format!("{method} {path} HTTP/1.1\r\n")));
    }
    let created: Value =
        serde_json::from_str(requests[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(created, Index::Accounts.specification(Preset::SmallCluster));
    let deleted: Value =
        serde_json::from_str(requests[5].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
        deleted,
        serde_json::json!({ "query": { "term": { "account_id": 9 } } })
    );
    assert!(requests[6].contains("Content-Type: application/x-ndjson\r\n"));
    assert!(requests[6]
        .ends_with("{\"index\":{\"_index\":\"tenant_accounts\",\"_id\":9}}\n{\"id\":9}\n"));
}

#[tokio::test]
async fn bulk_transport_rejects_partial_failures() {
    let elasticsearch = bulk_server(br#"{"errors":true,"items":[{"index":{"status":400}}]}"#);
    let error = elasticsearch
        .bulk(&[serde_json::json!({ "delete": { "_index": "accounts", "_id": 1 } })])
        .await
        .unwrap_err();
    assert!(matches!(error, mastodon::config::chewy::Error::Bulk(_)));
}
