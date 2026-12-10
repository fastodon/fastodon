use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::models::collection::{self, CollectionAttributes};
use mastodon::models::collection_item::{self, CollectionItemAttributes, Context, State};
use serde_json::Value;

const LOCAL_ACCOUNT: i64 = 9_696_000_001;
const REMOTE_ACCOUNT: i64 = 9_696_000_003;
const UNUSABLE_TAG: i64 = 9_696_100_001;
const USABLE_TAG: i64 = 9_696_100_002;

const SUPPORTED_LANGUAGES: [&str; 3] = ["en", "fr", "de"];

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/collection_validation.json")).expect("valid JSON")
}

fn expected(row: &Value) -> Vec<String> {
    row.get("port")
        .or_else(|| row.get("messages"))
        .and_then(Value::as_array)
        .expect("messages")
        .iter()
        .map(|message| message.as_str().expect("message").to_owned())
        .collect()
}

fn attributes(row: &Value) -> CollectionAttributes {
    let attrs = row["attrs"].as_object().expect("attrs");
    let string = |key: &str| attrs.get(key).and_then(Value::as_str).map(str::to_owned);
    CollectionAttributes {
        account_id: Some(LOCAL_ACCOUNT),
        name: string("name"),
        description: string("description"),
        description_html: string("description_html"),
        local: attrs.get("local").and_then(Value::as_bool),
        sensitive: attrs.get("sensitive").and_then(Value::as_bool),
        discoverable: attrs.get("discoverable").and_then(Value::as_bool),
        uri: string("uri"),
        original_number_of_items: attrs
            .get("original_number_of_items")
            .and_then(Value::as_i64)
            .map(|count| count as i32),
        language: string("language"),
        tag_id: attrs.get("tag_id").and_then(Value::as_i64),
        url: string("url"),
    }
}

#[test]
fn the_collection_messages_are_the_ones_rails_reports() {
    let document = document();
    let rows = document["collection"].as_array().expect("collection");
    assert!(rows.len() >= 17, "corpus shrank: {}", rows.len());

    assert_eq!(
        collection::MAX_ITEMS,
        document["max_items"].as_i64().expect("max_items")
    );
    assert_eq!(
        collection::NAME_LENGTH_HARD_LIMIT as i64,
        document["name_hard_limit"].as_i64().expect("name limit")
    );
    assert_eq!(
        collection::DESCRIPTION_LENGTH_HARD_LIMIT as i64,
        document["description_hard_limit"]
            .as_i64()
            .expect("description limit")
    );

    for row in rows {
        let attributes = attributes(row);
        let tag_usable = match attributes.tag_id {
            Some(UNUSABLE_TAG) => Some(false),
            Some(USABLE_TAG) => Some(true),
            _ => None,
        };
        let items = row.get("items").and_then(Value::as_i64).unwrap_or(0);
        let on_create = row.get("on_create").and_then(Value::as_array).map(|pair| {
            (
                pair[0].as_i64().expect("existing"),
                pair[1].as_i64().expect("limit"),
            )
        });

        let messages: Vec<String> = collection::validate(
            &attributes,
            tag_usable,
            items,
            &SUPPORTED_LANGUAGES,
            on_create,
        )
        .iter()
        .map(|error| error.message("en"))
        .collect();

        assert_eq!(
            messages,
            expected(row),
            "collection {:?}",
            row["label"].as_str().unwrap_or_default()
        );
    }
}

#[test]
fn the_collection_item_messages_are_the_ones_rails_reports() {
    let document = document();
    let rows = document["collection_item"]
        .as_array()
        .expect("collection_item");
    assert!(rows.len() >= 10, "corpus shrank: {}", rows.len());

    for row in rows {
        let attrs = row["attrs"].as_object().expect("attrs");
        let string = |key: &str| attrs.get(key).and_then(Value::as_str).map(str::to_owned);
        let account_id = attrs.get("account_id").and_then(Value::as_i64);
        let collection_local = row["kind"].as_str().expect("kind") == "local";
        let state = attrs
            .get("state")
            .and_then(Value::as_str)
            .and_then(State::from_name)
            .unwrap_or(State::Pending);

        let mut attributes = CollectionItemAttributes {
            collection_id: Some(1),
            account_id,
            activity_uri: string("activity_uri"),
            approval_uri: string("approval_uri"),
            object_uri: string("object_uri"),
            position: Some(
                attrs
                    .get("position")
                    .and_then(Value::as_i64)
                    .map(|value| value as i32)
                    .unwrap_or(1),
            ),
            state: Some(state.as_i32()),
            uri: string("uri"),
        };

        let context = Context {
            collection_local,
            account_local: account_id.map(|id| id == LOCAL_ACCOUNT),
            account_taken: false,
        };

        if collection_item::local_item_with_remote_account(&context)
            && attributes.activity_uri.is_none()
        {
            attributes.activity_uri = Some(collection_item::build_activity_uri(
                "https://local.example/users/coll-local",
            ));
        }

        let messages: Vec<String> = collection_item::validate(&attributes, Some(&context))
            .iter()
            .map(|error| error.message())
            .collect();

        assert_eq!(
            messages,
            expected(row),
            "collection item {:?}",
            row["label"].as_str().unwrap_or_default()
        );
    }

    assert_eq!(
        collection_item::validate(&CollectionItemAttributes::default(), None)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>(),
        ["Collection must exist"],
        "a dangling collection_id is the belongs_to failure, not a delegation crash"
    );

    assert_eq!(REMOTE_ACCOUNT, 9_696_000_003);
}
