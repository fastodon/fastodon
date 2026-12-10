use mastodon::app::lib::ostatus::tag_manager::OStatusTagManager;
use mastodon::app::lib::status_finder::{self, Error};
use mastodon::app::lib::tag_manager::TagManager;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/status_finder.json")).expect("fixture")
}

#[test]
fn status_finder_matches_rails() {
    let fixture = fixture();
    let tag_manager = TagManager::new(
        fixture["local_domain"].as_str().expect("local_domain"),
        fixture["web_domain"].as_str().expect("web_domain"),
    );

    let rows = fixture["status_finder"].as_array().expect("status_finder");
    let mut resolved = 0usize;
    let mut rejected = 0usize;
    let mut routing = 0usize;

    for row in rows {
        let url = row["url"].as_str().expect("url");
        let actual = status_finder::status_id(url, &tag_manager);

        match row.get("value").and_then(Value::as_str) {
            Some(expected) => {
                resolved += 1;
                assert_eq!(actual.as_deref(), Ok(expected), "{url}");
            }
            None => {
                let class = row["raise"].as_str().expect("raise");
                let expected = match class {
                    "ActionController::RoutingError" => {
                        routing += 1;
                        Error::Routing
                    }
                    "ActiveRecord::RecordNotFound" => {
                        rejected += 1;
                        match actual {
                            Err(
                                error @ (Error::NotAShowAction
                                | Error::NotLocal
                                | Error::NotAStatus),
                            ) => error,
                            other => panic!("{url}: expected a RecordNotFound, got {other:?}"),
                        }
                    }
                    other => panic!("{url}: unexpected upstream class {other}"),
                };
                assert_eq!(actual, Err(expected), "{url}");
            }
        }
    }

    assert!(resolved >= 7, "only {resolved} rows resolved");
    assert!(rejected >= 7, "only {rejected} rows were RecordNotFound");
    assert_eq!(routing, 1, "the RoutingError row must be exercised");
}

#[test]
fn ostatus_tag_manager_matches_rails() {
    let fixture = fixture();
    let manager = OStatusTagManager::new(fixture["local_domain"].as_str().expect("local_domain"));

    let unique = &fixture["unique_tag"];
    assert_eq!(
        manager.unique_tag(
            unique["date"].as_str().unwrap(),
            unique["id"].as_i64().unwrap(),
            unique["type"].as_str().unwrap(),
        ),
        unique["value"].as_str().unwrap()
    );

    let rows = fixture["tags"].as_array().expect("tags");
    let mut with_id = 0usize;
    let mut without_id = 0usize;
    for row in rows {
        let tag = row["tag"].as_str().expect("tag");
        let expected_type = row["expected_type"].as_str().expect("expected_type");
        assert_eq!(
            manager.is_local_id(tag),
            row["local_id"].as_bool().expect("local_id"),
            "local_id?({tag:?})"
        );
        let expected = row["to_local_id"].as_str();
        if expected.is_some() {
            with_id += 1;
        } else {
            without_id += 1;
        }
        assert_eq!(
            manager
                .unique_tag_to_local_id(tag, expected_type)
                .as_deref(),
            expected,
            "unique_tag_to_local_id({tag:?}, {expected_type:?})"
        );
    }
    assert!(with_id >= 3 && without_id >= 8, "{with_id}/{without_id}");
}
