use mastodon::models::status::Visibility;
use mastodon::policies::status_policy::{
    collection_item_revoke, media_attachment_download, poll_vote, AccountRelationshipPolicy,
    CollectionPolicy, StatusPolicyFacts,
};
use serde_json::Value;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/content_policies.jsonl"
);

fn show_facts(show: bool) -> StatusPolicyFacts {
    StatusPolicyFacts {
        author_unavailable: !show,
        visibility: Visibility::Public,
        author_id: 1,
        current_account_id: Some(2),
        current_account_has_domain: false,
        mentions_current: false,
        current_follows_author: false,
        author_blocks_current: false,
        author_domain_blocks_current: false,
        current_blocks_author: false,
    }
}

fn b(row: &Value, key: &str) -> bool {
    row[key]
        .as_bool()
        .unwrap_or_else(|| panic!("missing bool {key}"))
}

#[test]
fn content_policies_match_ruby() {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|e| panic!("{FIXTURE}: {e} — regenerate the fixtures"));
    let rows: Vec<Value> = body
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 62, "content_policies corpus changed size");

    for row in &rows {
        match row["policy"].as_str().unwrap() {
            "poll" => {
                let got = poll_vote(
                    &show_facts(b(row, "show")),
                    b(row, "viewer_blocks"),
                    b(row, "author_blocks"),
                );
                assert_eq!(got, b(row, "vote"), "poll {row:?}");
            }
            "media" => {
                let got = media_attachment_download(
                    b(row, "on_hold"),
                    b(row, "can_manage_reports"),
                    b(row, "status_present"),
                    &show_facts(b(row, "show")),
                );
                assert_eq!(got, b(row, "download"), "media {row:?}");
            }
            "collection" => {
                let policy = CollectionPolicy {
                    current_account_id: row["current_id"].as_i64(),
                    owner_id: 1,
                    owner_unavailable: b(row, "owner_unavailable"),
                    owner_blocks_viewer: b(row, "owner_blocks"),
                    user_signed_in: b(row, "signed_in"),
                };
                let label = row["label"].as_str().unwrap();
                assert_eq!(policy.index(), b(row, "index"), "collection index {label}");
                assert_eq!(policy.show(), b(row, "show"), "collection show {label}");
                assert_eq!(
                    policy.create(),
                    b(row, "create"),
                    "collection create {label}"
                );
                assert_eq!(
                    policy.owner(),
                    b(row, "update"),
                    "collection update {label}"
                );
                assert_eq!(
                    policy.owner(),
                    b(row, "destroy"),
                    "collection destroy {label}"
                );
            }
            "collection_item" => {
                assert_eq!(
                    collection_item_revoke(row["featured_id"].as_i64(), row["current_id"].as_i64()),
                    b(row, "revoke"),
                    "collection item {row:?}"
                );
            }
            "account_feature" => {
                let policy = AccountRelationshipPolicy {
                    current_account_id: Some(2),
                    record_id: 1,
                    featureable_by: b(row, "featureable"),
                    viewer_blocks_record: b(row, "viewer_blocks"),
                    record_blocks_viewer: b(row, "record_blocks"),
                    record_blocks_or_domain_blocks_viewer: false,
                };
                assert_eq!(
                    policy.feature(),
                    b(row, "feature"),
                    "account feature {row:?}"
                );
            }
            "account_ic" => {
                let policy = AccountRelationshipPolicy {
                    current_account_id: row["current_id"].as_i64(),
                    record_id: 1,
                    featureable_by: false,
                    viewer_blocks_record: false,
                    record_blocks_viewer: false,
                    record_blocks_or_domain_blocks_viewer: b(row, "record_blocks_or_domain"),
                };
                assert_eq!(
                    policy.index_collections(),
                    b(row, "index_collections"),
                    "account index_collections {row:?}"
                );
            }
            "account_if" => {
                let policy = AccountRelationshipPolicy {
                    current_account_id: row["current_id"].as_i64(),
                    record_id: row["record_id"].as_i64().unwrap(),
                    featureable_by: false,
                    viewer_blocks_record: false,
                    record_blocks_viewer: false,
                    record_blocks_or_domain_blocks_viewer: false,
                };
                assert_eq!(
                    policy.index_featured_in_collections(),
                    b(row, "index_featured"),
                    "account index_featured {row:?}"
                );
            }
            other => panic!("unknown policy: {other}"),
        }
    }
}
