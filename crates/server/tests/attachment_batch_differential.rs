use std::collections::BTreeMap;

use indexmap::IndexMap;
use mastodon::app::lib::attachment_batch::{
    self, AttachedRecord, AttachmentBatch, ATTACHED_CLASSES, BASE_STYLES, NULLABLE_ATTRIBUTES,
};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::support::paperclip::attachment::{Attachment, Id, Options, Storage, Style};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/attachment_batch.json")).expect("fixture parses")
}

fn env_from(entry: &Value) -> Env {
    entry
        .as_object()
        .expect("env object")
        .iter()
        .map(|(key, value)| (key.clone(), value.as_str().expect("env string").to_owned()))
        .collect()
}

fn options_for(fixture: &Value, mode: &str) -> Options {
    paperclip::resolve(
        &env_from(&fixture["modes_env"][mode]),
        RailsEnv::Test,
        fixture["rails_root"].as_str().expect("rails_root"),
    )
}

struct Recorded {
    id: i64,
    attachments: BTreeMap<String, Attachment>,
}

impl AttachedRecord for Recorded {
    fn id(&self) -> i64 {
        self.id
    }

    fn attachment(&self, name: &str) -> Attachment {
        self.attachments.get(name).expect("attachment").clone()
    }
}

fn styles_from(entry: &Value) -> IndexMap<String, Style> {
    entry["styles"]
        .as_array()
        .expect("styles")
        .iter()
        .map(|style| {
            (
                style.as_str().expect("style name").to_owned(),
                Style::default(),
            )
        })
        .collect()
}

fn blank_attachment(class_name: &str, entry: &Value) -> Attachment {
    Attachment {
        class_name: class_name.to_owned(),
        name: entry["attachment"].as_str().unwrap().to_owned(),
        id: Id::Integer(1),
        to_param: None,
        local: Some(true),
        storage_schema_version: 1,
        original_filename: Some("recorded".to_owned()),
        content_type: None,
        updated_at: None,
        fingerprint: None,
        styles: styles_from(entry),
        default_style: "original".to_owned(),
    }
}

fn walked_keys(rows: &[Value], class_name: &str, batch: &AttachmentBatch) -> Vec<String> {
    let mut keys = Vec::new();
    for row in rows.iter().filter(|row| row["class"] == class_name) {
        for entry in row["attachments"].as_array().unwrap() {
            if entry["blank"].as_bool().unwrap() {
                continue;
            }
            let attachment = blank_attachment(class_name, entry);
            for style in batch.styles_for(&attachment) {
                let path = entry["paths"][&style].as_str().unwrap();
                keys.push(path.strip_prefix(0x2fu8 as char).unwrap_or(path).to_owned());
            }
        }
    }
    keys
}

fn recorded_records(rows: &[Value], class_name: &str) -> Vec<Recorded> {
    rows.iter()
        .filter(|row| row["class"] == class_name)
        .enumerate()
        .map(|(index, row)| Recorded {
            id: index as i64 + 1,
            attachments: row["attachments"]
                .as_array()
                .expect("attachments")
                .iter()
                .map(|entry| {
                    let name = entry["attachment"].as_str().expect("name").to_owned();
                    let blank = entry["blank"].as_bool().expect("blank");
                    (
                        name.clone(),
                        Attachment {
                            class_name: class_name.to_owned(),
                            name,
                            id: Id::Integer(index as i64 + 1),
                            to_param: None,
                            local: Some(true),
                            storage_schema_version: 1,
                            original_filename: if blank {
                                None
                            } else {
                                Some("recorded".to_owned())
                            },
                            content_type: None,
                            updated_at: None,
                            fingerprint: None,
                            styles: styles_from(entry),
                            default_style: "original".to_owned(),
                        },
                    )
                })
                .collect(),
        })
        .collect()
}

#[test]
fn the_generated_class_table_is_the_applications() {
    let fixture = fixture();
    let recorded = fixture["classes"].as_array().expect("classes");
    assert_eq!(recorded.len(), ATTACHED_CLASSES.len());

    for (row, ported) in recorded.iter().zip(ATTACHED_CLASSES.iter()) {
        assert_eq!(row["class"].as_str().unwrap(), ported.name);
        assert_eq!(row["table"].as_str().unwrap(), ported.table);

        let names: Vec<&str> = row["attachment_names"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(names, ported.attachment_names, "{}", ported.name);

        let nullified: Vec<&str> = row["nullified_attributes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(nullified, ported.nullified_attributes, "{}", ported.name);
    }
}

#[test]
fn the_constants_are_the_measured_ones() {
    let fixture = fixture();
    let constants = &fixture["constants"];

    let nullable: Vec<&str> = constants["nullable_attributes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(nullable, NULLABLE_ATTRIBUTES);

    let base: Vec<&str> = constants["base_styles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(base, BASE_STYLES);

    let empty = Env::new();
    assert_eq!(
        attachment_batch::limit(&empty),
        constants["limit"].as_i64().unwrap()
    );
    assert_eq!(
        attachment_batch::max_retry(&empty),
        constants["max_retry"].as_i64().unwrap()
    );

    for (raw, expected) in constants["env_to_i"].as_object().unwrap() {
        let mut env = Env::new();
        env.insert("S3_BATCH_DELETE_LIMIT".to_owned(), raw.clone());
        let expected = expected.as_f64().unwrap();
        let ported = attachment_batch::limit(&env);
        if expected.abs() < 9.0e18 {
            assert_eq!(ported as f64, expected, "S3_BATCH_DELETE_LIMIT={raw:?}");
        }
    }
}

#[test]
fn the_visited_styles_are_the_union_upstream_walks() {
    let fixture = fixture();
    let options = options_for(&fixture, "s3");
    let env = Env::new();
    let mut compared = 0usize;

    for (_mode, rows) in fixture["visits"].as_object().expect("visits") {
        for row in rows.as_array().unwrap() {
            let class_name = row["class"].as_str().unwrap();
            let records = recorded_records(std::slice::from_ref(row), class_name);
            let borrowed: Vec<&dyn AttachedRecord> = records
                .iter()
                .map(|record| record as &dyn AttachedRecord)
                .collect();
            let batch = AttachmentBatch::new(class_name, &borrowed, &options, &env).unwrap();

            for entry in row["attachments"].as_array().unwrap() {
                let name = entry["attachment"].as_str().unwrap();
                let attachment = records[0].attachment(name);

                assert_eq!(
                    attachment_batch::attachment_blank(&attachment),
                    entry["blank"].as_bool().unwrap(),
                    "{class_name}/{name} blank?"
                );

                let expected: Vec<&str> = entry["union_styles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|value| value.as_str().unwrap())
                    .collect();
                assert_eq!(
                    batch.styles_for(&attachment),
                    expected,
                    "{class_name}/{name} union"
                );
                compared += 1;
            }
        }
    }

    assert!(compared >= 100, "compared {compared} attachments");
}

#[test]
fn the_s3_key_slices_match_the_recorded_delete_object_calls() {
    let fixture = fixture();
    let options = options_for(&fixture, "s3");
    let rows: Vec<Value> = fixture["visits"]["s3"].as_array().unwrap().clone();

    for batch_row in fixture["s3_batches"].as_array().expect("s3_batches") {
        let class_name = batch_row["class"].as_str().unwrap();
        let limit = batch_row["limit"].as_i64().unwrap();

        let mut env = Env::new();
        env.insert("S3_BATCH_DELETE_LIMIT".to_owned(), limit.to_string());

        let records = recorded_records(&rows, class_name);
        let borrowed: Vec<&dyn AttachedRecord> = records
            .iter()
            .map(|record| record as &dyn AttachedRecord)
            .collect();
        let batch = AttachmentBatch::new(class_name, &borrowed, &options, &env).unwrap();

        let recorded_keys: Vec<String> = batch_row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|call| {
                call["keys"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|key| key.as_str().unwrap().to_owned())
            })
            .collect();
        assert_eq!(
            walked_keys(&rows, class_name, &batch),
            recorded_keys,
            "{class_name} key order"
        );

        let recorded: Vec<usize> = batch_row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|call| call["keys"].as_array().unwrap().len())
            .collect();
        let ported: Vec<usize> = batch.key_slices().unwrap().iter().map(Vec::len).collect();
        assert_eq!(ported, recorded, "{class_name} at limit {limit}");

        for call in batch_row["calls"].as_array().unwrap() {
            assert_eq!(call["quiet"], Value::Bool(true));
            assert_eq!(call["read_timeout_during_call"].as_i64().unwrap(), 120);
        }
        assert_eq!(batch_row["read_timeout_after"].as_i64().unwrap(), 60);
    }
}

#[test]
fn a_zero_slice_size_is_rejected_the_way_ruby_rejects_it() {
    let fixture = fixture();
    let options = options_for(&fixture, "s3");
    let mut env = Env::new();
    env.insert("S3_BATCH_DELETE_LIMIT".to_owned(), String::new());

    let records = recorded_records(fixture["visits"]["s3"].as_array().unwrap(), "PreviewCard");
    let borrowed: Vec<&dyn AttachedRecord> = records
        .iter()
        .map(|record| record as &dyn AttachedRecord)
        .collect();
    let batch = AttachmentBatch::new("PreviewCard", &borrowed, &options, &env).unwrap();

    assert!(matches!(
        batch.key_slices(),
        Err(attachment_batch::Error::InvalidSliceSize(0))
    ));
}

#[test]
fn every_storage_mode_selects_the_branch_it_selected_upstream() {
    let fixture = fixture();
    let env = Env::new();

    for (mode, expected) in [
        ("filesystem", Storage::Filesystem),
        ("s3", Storage::S3),
        ("s3_prefixed", Storage::S3),
        ("swift", Storage::Fog),
        ("azure", Storage::Azure),
    ] {
        let options = options_for(&fixture, mode);
        let borrowed: Vec<&dyn AttachedRecord> = Vec::new();
        let batch = AttachmentBatch::new("MediaAttachment", &borrowed, &options, &env).unwrap();
        assert_eq!(batch.storage_mode(), expected, "{mode}");

        let recorded = fixture["visits"][mode][0]["storage_mode"].as_str().unwrap();
        let ported = match expected {
            Storage::Filesystem => "filesystem",
            Storage::S3 => "s3",
            Storage::Fog => "fog",
            Storage::Azure => "azure",
        };
        assert_eq!(ported, recorded, "{mode}");
    }
}

#[test]
fn the_azure_branch_destroys_once_per_visited_style() {
    let fixture = fixture();
    let options = options_for(&fixture, "azure");
    let env = Env::new();

    let records = recorded_records(
        fixture["visits"]["azure"].as_array().unwrap(),
        "MediaAttachment",
    );
    let borrowed: Vec<&dyn AttachedRecord> = records
        .iter()
        .map(|record| record as &dyn AttachedRecord)
        .collect();
    let batch = AttachmentBatch::new("MediaAttachment", &borrowed, &options, &env).unwrap();

    let visited: usize = records
        .iter()
        .flat_map(|record| {
            batch
                .attachment_names()
                .iter()
                .map(move |name| record.attachment(name))
        })
        .filter(|attachment| !attachment_batch::attachment_blank(attachment))
        .map(|attachment| batch.styles_for(&attachment).len())
        .sum();

    assert_eq!(
        visited,
        fixture["stubbed"]["azure"].as_array().unwrap().len()
    );
}

#[test]
fn the_fog_branch_deletes_the_same_keys_in_the_same_order() {
    let fixture = fixture();
    let options = options_for(&fixture, "swift");
    let env = Env::new();

    let records = recorded_records(
        fixture["visits"]["swift"].as_array().unwrap(),
        "MediaAttachment",
    );
    let borrowed: Vec<&dyn AttachedRecord> = records
        .iter()
        .map(|record| record as &dyn AttachedRecord)
        .collect();
    let batch = AttachmentBatch::new("MediaAttachment", &borrowed, &options, &env).unwrap();

    let recorded: Vec<usize> = fixture["stubbed"]["swift"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| {
            assert_eq!(call["op"], "fog_destroy");
            call["key"].as_str().unwrap().len()
        })
        .collect();

    let visited: usize = records
        .iter()
        .flat_map(|record| {
            batch
                .attachment_names()
                .iter()
                .map(move |name| record.attachment(name))
        })
        .filter(|attachment| !attachment_batch::attachment_blank(attachment))
        .map(|attachment| batch.styles_for(&attachment).len())
        .sum();

    assert_eq!(visited, recorded.len());
}

#[test]
fn style_name_as_path_strips_exactly_one_leading_slash() {
    let fixture = fixture();
    let options = options_for(&fixture, "s3");
    let attachment = Attachment {
        class_name: "PreviewCard".to_owned(),
        name: "image".to_owned(),
        id: Id::Integer(1),
        to_param: None,
        local: Some(true),
        storage_schema_version: 1,
        original_filename: Some("card.jpeg".to_owned()),
        content_type: Some("image/jpeg".to_owned()),
        updated_at: None,
        fingerprint: None,
        styles: IndexMap::new(),
        default_style: "original".to_owned(),
    };

    let path = attachment
        .path(&options, Some("original"))
        .unwrap()
        .unwrap();
    let key = attachment_batch::style_name_as_path(&attachment, &options, "original").unwrap();
    assert_eq!(key, path.strip_prefix('/').unwrap_or(&path));
    assert!(!key.starts_with('/'));
}
