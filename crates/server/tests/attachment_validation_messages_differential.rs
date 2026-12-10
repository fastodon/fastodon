use mastodon::config::env::Env;
use mastodon::models::backup;
use mastodon::models::custom_emoji::NewCustomEmoji;
use mastodon::models::preview_card;
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/attachment_validation_messages.json"))
        .expect("valid JSON")
}

fn expected(row: &Value) -> Vec<String> {
    row["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message.as_str().expect("message").to_owned())
        .collect()
}

fn emoji(row: &Value) -> NewCustomEmoji {
    NewCustomEmoji {
        shortcode: row["shortcode"].as_str().expect("shortcode").to_owned(),
        domain: row["domain"].as_str().map(str::to_owned),
        category_id: None,
        disabled: false,
        visible_in_picker: true,
        image_content_type: row["image_content_type"].as_str().map(str::to_owned),
        image_file_name: row["image_file_name"].as_str().map(str::to_owned),
        image_file_size: row["image_file_size"].as_i64().map(|size| size as i32),
        image_remote_url: None,
        image_storage_schema_version: None,
        image_updated_at: None,
        uri: None,
    }
}

#[test]
fn the_custom_emoji_messages_are_the_ones_rails_reports() {
    let document = document();
    let rows = document["custom_emoji"].as_array().expect("custom_emoji");
    assert!(rows.len() >= 15, "corpus shrank: {}", rows.len());

    for row in rows {
        let taken = row["shortcode_taken"].as_bool().expect("shortcode_taken");
        let mut actual = emoji(row).validation_messages("en", taken);
        let mut wanted = expected(row);
        actual.sort();
        wanted.sort();
        assert_eq!(
            actual, wanted,
            "custom emoji {row:?}: upstream orders the image validators by \
             Paperclip::Validators.constants, which is not stable across processes, \
             so only the set is pinned"
        );
    }
}

#[test]
fn the_preview_card_messages_are_the_ones_rails_reports_in_order() {
    let document = document();
    let rows = document["preview_card"].as_array().expect("preview_card");
    assert!(rows.len() >= 10, "corpus shrank: {}", rows.len());

    for row in rows {
        let actual = preview_card::validation_messages(
            "en",
            row["url"].as_str().expect("url"),
            row["url_taken"].as_bool().expect("url_taken"),
            row["image_content_type"].as_str(),
            row["image_file_size"].as_i64(),
        );
        assert_eq!(actual, expected(row), "preview card {row:?}");
    }
}

#[test]
fn the_backup_messages_and_s3_permission_are_the_ones_rails_reports() {
    let document = document();
    let rows = document["backup"].as_array().expect("backup");
    assert_eq!(rows.len(), 7, "corpus shrank");

    for row in rows {
        let actual = backup::validate_record(
            row["user_present"].as_bool().expect("user_present"),
            row["dump_content_type"].as_str(),
        )
        .into_iter()
        .map(|error| error.message("en"))
        .collect::<Vec<_>>();
        assert_eq!(actual, expected(row), "backup {row:?}");
    }

    for (name, value) in [
        ("unset", None),
        ("", Some("")),
        ("public-read", Some("public-read")),
    ] {
        let env = value
            .map(|value| {
                [("S3_PERMISSION".to_owned(), value.to_owned())]
                    .into_iter()
                    .collect()
            })
            .unwrap_or_else(Env::new);
        assert_eq!(
            backup::dump_s3_permission(&env),
            document["backup_s3_permissions"][name].as_str(),
            "S3_PERMISSION={name:?}"
        );
    }
}
