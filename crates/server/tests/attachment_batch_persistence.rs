use mastodon::app::lib::attachment_batch::{AttachedRecord, AttachmentBatch};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::support::paperclip::attachment::{Attachment, Id, Options};
use serde_json::Value;
use sqlx::PgPool;

const PREVIEW_CARD_BASE: i64 = 9_931_000;
const CUSTOM_EMOJI_BASE: i64 = 9_931_100;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/attachment_batch.json")).expect("valid JSON")
}

fn options(fixture: &Value) -> Options {
    paperclip::resolve(
        &Env::new(),
        RailsEnv::Test,
        fixture["rails_root"].as_str().expect("rails_root"),
    )
}

struct Blank {
    id: i64,
    class_name: &'static str,
}

impl AttachedRecord for Blank {
    fn id(&self) -> i64 {
        self.id
    }

    fn attachment(&self, name: &str) -> Attachment {
        Attachment {
            class_name: self.class_name.to_owned(),
            name: name.to_owned(),
            id: Id::Integer(self.id),
            to_param: None,
            local: Some(true),
            storage_schema_version: 1,
            original_filename: None,
            content_type: None,
            updated_at: None,
            fingerprint: None,
            styles: indexmap::IndexMap::new(),
            default_style: "original".to_owned(),
        }
    }
}

fn blank(id: i64, class_name: &'static str) -> Blank {
    Blank { id, class_name }
}

async fn cleanup_preview_cards(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id >= $1 AND id < $2")
        .bind(PREVIEW_CARD_BASE)
        .bind(PREVIEW_CARD_BASE + 100)
        .execute(pool)
        .await;
}

async fn cleanup_custom_emojis(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE id >= $1 AND id < $2")
        .bind(CUSTOM_EMOJI_BASE)
        .bind(CUSTOM_EMOJI_BASE + 100)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn clear_nulls_exactly_the_columns_update_all_nulled() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let options = options(&fixture);
    let entry = &fixture["database"]["clear"];
    let before = entry["before"].as_array().expect("before");
    let after = entry["after"].as_array().expect("after");

    cleanup_preview_cards(&pool).await;

    for (position, row) in before.iter().enumerate() {
        sqlx::query(
            "INSERT INTO preview_cards \
             (id, url, image_file_name, image_content_type, image_file_size, \
              image_updated_at, image_storage_schema_version, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, to_timestamp(1700000000), $6, now(), now())",
        )
        .bind(PREVIEW_CARD_BASE + position as i64)
        .bind(format!("https://batch.example/{position}"))
        .bind(row["image_file_name"].as_str())
        .bind(row["image_content_type"].as_str())
        .bind(
            row["image_file_size"]
                .as_str()
                .map(|value| value.parse::<i32>().expect("size")),
        )
        .bind(
            row["image_storage_schema_version"]
                .as_str()
                .map(|value| value.parse::<i32>().expect("version")),
        )
        .execute(&pool)
        .await
        .expect("insert");
    }

    let cleared: Vec<Blank> = entry["cleared_positions"]
        .as_array()
        .expect("positions")
        .iter()
        .map(|position| {
            blank(
                PREVIEW_CARD_BASE + position.as_i64().expect("position"),
                "PreviewCard",
            )
        })
        .collect();
    let borrowed: Vec<&dyn AttachedRecord> = cleared
        .iter()
        .map(|record| record as &dyn AttachedRecord)
        .collect();

    let batch = AttachmentBatch::new("PreviewCard", &borrowed, &options, &Env::new()).unwrap();
    let affected = batch.update_all(&pool).await.expect("update_all");
    assert_eq!(affected as usize, cleared.len());

    for (position, expected) in after.iter().enumerate() {
        let row: (Option<String>, Option<String>, Option<i32>, Option<i32>) = sqlx::query_as(
            "SELECT image_file_name, image_content_type, image_file_size, \
             image_storage_schema_version FROM preview_cards WHERE id = $1",
        )
        .bind(PREVIEW_CARD_BASE + position as i64)
        .fetch_one(&pool)
        .await
        .expect("row");

        assert_eq!(row.0.as_deref(), expected["image_file_name"].as_str());
        assert_eq!(row.1.as_deref(), expected["image_content_type"].as_str());
        assert_eq!(
            row.2.map(|value| value.to_string()),
            expected["image_file_size"].as_str().map(str::to_owned)
        );
        assert_eq!(
            row.3.map(|value| value.to_string()),
            expected["image_storage_schema_version"]
                .as_str()
                .map(str::to_owned),
            "storage_schema_version is NOT in nullified_attributes"
        );
    }

    cleanup_preview_cards(&pool).await;
}

#[tokio::test]
async fn delete_removes_only_the_batched_ids() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let options = options(&fixture);
    let entry = &fixture["database"]["delete"];

    cleanup_custom_emojis(&pool).await;

    let seeded = entry["before_positions"].as_array().expect("positions");
    for position in seeded {
        let position = position.as_i64().expect("position");
        sqlx::query(
            "INSERT INTO custom_emojis \
             (id, shortcode, domain, image_file_name, image_content_type, image_file_size, \
              image_updated_at, image_storage_schema_version, created_at, updated_at) \
             VALUES ($1, $2, NULL, $3, 'image/png', 100, to_timestamp(1700000000), 1, now(), now())",
        )
        .bind(CUSTOM_EMOJI_BASE + position)
        .bind(format!("batchemoji{position}"))
        .bind(format!("e{position}.png"))
        .execute(&pool)
        .await
        .expect("insert");
    }

    let deleted: Vec<Blank> = entry["deleted_positions"]
        .as_array()
        .expect("positions")
        .iter()
        .map(|position| {
            blank(
                CUSTOM_EMOJI_BASE + position.as_i64().expect("position"),
                "CustomEmoji",
            )
        })
        .collect();
    let borrowed: Vec<&dyn AttachedRecord> = deleted
        .iter()
        .map(|record| record as &dyn AttachedRecord)
        .collect();

    let batch = AttachmentBatch::new("CustomEmoji", &borrowed, &options, &Env::new()).unwrap();
    let affected = batch.delete_all(&pool).await.expect("delete_all");
    assert_eq!(affected as usize, deleted.len());

    let surviving: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM custom_emojis WHERE id >= $1 AND id < $2 ORDER BY id")
            .bind(CUSTOM_EMOJI_BASE)
            .bind(CUSTOM_EMOJI_BASE + 100)
            .fetch_all(&pool)
            .await
            .expect("select");

    let expected: Vec<i64> = entry["surviving_positions"]
        .as_array()
        .expect("positions")
        .iter()
        .map(|position| CUSTOM_EMOJI_BASE + position.as_i64().expect("position"))
        .collect();
    assert_eq!(surviving, expected);

    cleanup_custom_emojis(&pool).await;
}
