use std::collections::BTreeSet;

use indexmap::IndexMap;
use mastodon::app::helpers::routing_helper::{self, AssetConfig};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::config::routes::Routes;
use mastodon::support::paperclip::attachment::{
    Attachment, Id, Options, Storage, Style, UrlOverrides,
};
use mastodon::support::paperclip::attachment_kinds::ATTACHMENT_KINDS;
use mastodon::support::paperclip::{interpolations, url_generator};
use serde_json::Value;

fn fixture() -> Value {
    let raw = include_str!("fixtures/paperclip_url.json");
    serde_json::from_str(raw).expect("fixture parses")
}

enum Outcome {
    Value(String),
    Raised(String),
}

fn outcome(value: &Value) -> Outcome {
    match value {
        Value::String(text) => Outcome::Value(text.clone()),
        Value::Null => Outcome::Raised("nil".into()),
        Value::Object(map) => Outcome::Raised(
            map.get("raise")
                .and_then(Value::as_str)
                .unwrap_or("<unknown>")
                .to_owned(),
        ),
        other => panic!("unexpected recorded outcome {other:?}"),
    }
}

fn assert_same<E: std::fmt::Debug>(recorded: &Value, actual: Result<String, E>, label: &str) {
    match (outcome(recorded), actual) {
        (Outcome::Value(expected), Ok(actual)) => {
            assert_eq!(actual, expected, "{label}");
        }
        (Outcome::Raised(_), Err(_)) => {}
        (Outcome::Value(expected), Err(error)) => {
            panic!("{label}: upstream produced {expected:?}, port failed with {error:?}");
        }
        (Outcome::Raised(message), Ok(actual)) => {
            panic!("{label}: upstream raised {message}, port produced {actual:?}");
        }
    }
}

fn assert_same_optional<E: std::fmt::Debug>(
    recorded: &Value,
    actual: Result<Option<String>, E>,
    label: &str,
) {
    match (recorded, actual) {
        (Value::Null, Ok(None)) => {}
        (Value::Null, Ok(Some(actual))) => {
            panic!("{label}: upstream path was nil, port produced {actual:?}")
        }
        (Value::String(expected), Ok(Some(actual))) => assert_eq!(&actual, expected, "{label}"),
        (Value::String(expected), Ok(None)) => {
            panic!("{label}: upstream path was {expected:?}, port produced nil")
        }
        (Value::Object(_), Err(_)) => {}
        (recorded, actual) => panic!("{label}: upstream {recorded:?}, port {actual:?}"),
    }
}

#[test]
fn the_attachment_kind_table_is_the_applications() {
    let fixture = fixture();
    let recorded: Vec<(String, String, String, String)> = fixture["attachment_kinds"]
        .as_array()
        .expect("array")
        .iter()
        .map(|row| {
            let row = row.as_array().expect("row");
            (
                row[0].as_str().unwrap().to_owned(),
                row[1].as_str().unwrap().to_owned(),
                row[2].as_str().unwrap().to_owned(),
                row[3].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let ported: Vec<(String, String, String, String)> = ATTACHMENT_KINDS
        .iter()
        .map(|(class_name, name, class_token, attachment_token)| {
            (
                (*class_name).to_owned(),
                (*name).to_owned(),
                (*class_token).to_owned(),
                (*attachment_token).to_owned(),
            )
        })
        .collect();
    assert_eq!(ported, recorded);
    assert!(!recorded.is_empty());
}

#[test]
fn the_interpolator_order_matches_rails() {
    let fixture = fixture();

    let pristine: Vec<String> = fixture["interpolators_pristine"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| pair.as_array().unwrap()[1].as_str().unwrap().to_owned())
        .collect();
    let ported: Vec<String> = interpolations::interpolators(Storage::Filesystem)
        .into_iter()
        .map(|(_, token)| token)
        .collect();
    assert_eq!(ported, pristine, "filesystem (no storage interpolations)");

    let after: Vec<String> = fixture["interpolators_after_all_storages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| pair.as_array().unwrap()[1].as_str().unwrap().to_owned())
        .collect();
    let mut union: BTreeSet<String> = BTreeSet::new();
    for storage in [
        Storage::Filesystem,
        Storage::S3,
        Storage::Fog,
        Storage::Azure,
    ] {
        for (_, token) in interpolations::interpolators(storage) {
            union.insert(token);
        }
    }
    let mut union: Vec<String> = union.into_iter().collect();
    union.reverse();
    assert_eq!(union, after, "union of every storage's interpolations");
}

fn env_from(value: &Value) -> Env {
    value
        .as_object()
        .expect("env object")
        .iter()
        .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
        .collect()
}

fn attachment_from(facts: &Value) -> Attachment {
    let styles: IndexMap<String, Style> = match &facts["styles"] {
        Value::Object(map) if !map.contains_key("raise") => map
            .iter()
            .map(|(name, format)| {
                (
                    name.clone(),
                    Style {
                        format: format.as_str().map(str::to_owned),
                        ..Style::default()
                    },
                )
            })
            .collect(),
        _ => IndexMap::new(),
    };

    Attachment {
        class_name: facts["class_name"].as_str().expect("class_name").to_owned(),
        name: facts["name"].as_str().expect("name").to_owned(),
        id: match &facts["id"] {
            Value::Number(number) => Id::Integer(number.as_i64().expect("i64")),
            Value::String(text) => Id::Text(text.clone()),
            Value::Null => Id::Nil,
            other => panic!("unexpected id {other:?}"),
        },
        to_param: facts["to_param"].as_str().map(str::to_owned),
        local: match &facts["local"] {
            Value::Bool(local) => Some(*local),
            _ => None,
        },
        storage_schema_version: facts["storage_schema_version"]
            .as_i64()
            .expect("storage_schema_version") as i32,
        original_filename: facts["original_filename"].as_str().map(str::to_owned),
        content_type: facts["content_type"].as_str().map(str::to_owned),
        updated_at: facts["updated_at"].as_i64(),
        fingerprint: facts["fingerprint"].as_str().map(str::to_owned),
        styles,
        default_style: facts["default_style"]
            .as_str()
            .expect("default_style")
            .to_owned(),
    }
}

fn resolved_options(fixture: &Value, mode: &str) -> Options {
    let entry = &fixture["modes"][mode];
    paperclip::resolve(
        &env_from(&entry["env"]),
        RailsEnv::Test,
        fixture["rails_root"].as_str().expect("rails_root"),
    )
}

#[test]
fn urls_and_paths_match_across_every_storage_configuration() {
    let fixture = fixture();
    let modes = fixture["modes"].as_object().expect("modes");
    assert!(modes.len() >= 12, "the matrix should cover every branch");

    let mut compared = 0usize;
    for (mode, entry) in modes {
        let options = resolved_options(&fixture, mode);

        let recorded = &entry["resolved_options"];
        let recorded = if recorded.is_null() {
            &entry["cases"][0]["resolved_options"]
        } else {
            recorded
        };
        assert_eq!(
            options.path,
            recorded["path"].as_str().unwrap(),
            "{mode}: :path"
        );
        assert_eq!(
            options.url,
            recorded["url"].as_str().unwrap(),
            "{mode}: :url"
        );
        assert_eq!(
            options.default_url,
            recorded["default_url"].as_str().unwrap(),
            "{mode}: :default_url"
        );
        assert_eq!(
            options.use_timestamp,
            recorded["use_timestamp"].as_bool().unwrap(),
            "{mode}: :use_timestamp"
        );
        assert_eq!(
            options.escape_url,
            recorded["escape_url"].as_bool().unwrap(),
            "{mode}: :escape_url"
        );

        for case in entry["cases"].as_array().expect("cases") {
            let name = case["name"].as_str().unwrap();
            let facts = &case["facts"];
            let attachment = attachment_from(facts);

            if let Some(expected) = facts["class_token"].as_str() {
                assert_eq!(
                    attachment.class_token().unwrap(),
                    expected,
                    "{mode}/{name}: :class"
                );
            }
            if let Some(expected) = facts["attachment_token"].as_str() {
                assert_eq!(
                    attachment.attachment_token().unwrap(),
                    expected,
                    "{mode}/{name}: :attachment"
                );
            }

            for (style_key, recorded) in case["styles"].as_object().expect("styles") {
                let style = if style_key == "(default)" {
                    None
                } else {
                    Some(style_key.as_str())
                };

                assert_same(
                    &recorded["url"],
                    attachment.url(&options, style, UrlOverrides::NONE),
                    &format!("{mode}/{name}/{style_key}: url"),
                );
                assert_same(
                    &recorded["url_unescaped"],
                    attachment.url(
                        &options,
                        style,
                        UrlOverrides {
                            escape: Some(false),
                            ..UrlOverrides::NONE
                        },
                    ),
                    &format!("{mode}/{name}/{style_key}: url(escape: false)"),
                );
                assert_same(
                    &recorded["url_timestamped"],
                    attachment.url(
                        &options,
                        style,
                        UrlOverrides {
                            timestamp: Some(true),
                            ..UrlOverrides::NONE
                        },
                    ),
                    &format!("{mode}/{name}/{style_key}: url(timestamp: true)"),
                );
                assert_same_optional(
                    &recorded["path"],
                    attachment.path(&options, style),
                    &format!("{mode}/{name}/{style_key}: path"),
                );
                assert_same(
                    &recorded["content_type_extension"],
                    interpolations::interpolate(
                        ":content_type_extension",
                        &attachment,
                        &options,
                        style.unwrap_or(&attachment.default_style),
                    ),
                    &format!("{mode}/{name}/{style_key}: :content_type_extension"),
                );
                compared += 5;
            }
        }
    }
    assert!(compared > 2_000, "compared only {compared} values");
}

#[test]
fn the_url_escaper_matches_over_the_ascii_sweep_and_the_hostile_strings() {
    let fixture = fixture();
    let rows = fixture["escape_url"].as_array().expect("escape_url");
    assert!(rows.len() > 140);
    for row in rows {
        let source = row["in"].as_str().expect("in");
        assert_same(
            &row["out"],
            Ok::<_, ()>(url_generator::escape_url(source)),
            &format!("escape_url({source:?})"),
        );
    }
}

#[test]
fn uri_join_matches_the_ruby_stdlib() {
    let fixture = fixture();
    let rows = fixture["uri_join"].as_array().expect("uri_join");
    let mut raised = 0usize;
    for row in rows {
        let base = row["base"].as_str().unwrap();
        let reference = row["ref"].as_str().unwrap();
        if matches!(outcome(&row["out"]), Outcome::Raised(_)) {
            raised += 1;
        }
        assert_same(
            &row["out"],
            mastodon::vendor::ruby_uri::join(base, reference),
            &format!("URI.join({base:?}, {reference:?})"),
        );
    }
    assert!(raised >= 6, "only {raised} rejecting rows");
    assert!(rows.len() - raised >= 15);
}

fn asset_config(asset_host: Option<&str>, use_storage: bool) -> AssetConfig {
    AssetConfig {
        asset_host: asset_host.map(str::to_owned),
        relative_url_root: None,
        use_s3: use_storage,
        use_swift: false,
    }
}

#[test]
fn asset_url_matches_action_view() {
    let fixture = fixture();
    for row in fixture["asset_url"].as_array().expect("asset_url") {
        let host = row["asset_host"].as_str();
        let source = row["source"].as_str().unwrap();
        assert_same(
            &row["out"],
            routing_helper::asset_url(source, &asset_config(host, false)),
            &format!("asset_url({source:?}, host {host:?})"),
        );
    }
}

fn routes_from(fixture: &Value) -> Routes {
    let root_url = fixture["root_url"].as_str().expect("root_url");
    let (scheme, rest) = root_url.split_once("://").expect("scheme");
    Routes::new(rest.trim_end_matches('/'), scheme == "https")
}

#[test]
fn full_asset_url_matches_the_routing_helper() {
    let fixture = fixture();
    let routes = routes_from(&fixture);
    let rows = fixture["full_asset_url"]
        .as_array()
        .expect("full_asset_url");
    assert!(rows.len() > 100);
    for row in rows {
        let host = row["asset_host_config"].as_str();
        let use_storage = row["use_storage"].as_bool().unwrap();
        let source = row["source"].as_str().unwrap();
        let config = asset_config(host, use_storage);

        assert_same(
            &row["asset_host"],
            Ok::<_, ()>(config.asset_host(&routes)),
            "asset_host",
        );
        assert_same(
            &row["out"],
            routing_helper::full_asset_url(source, &config, &routes),
            &format!("full_asset_url({source:?}, host {host:?}, storage {use_storage})"),
        );
    }
}

#[test]
fn the_emoji_map_matches_end_to_end_in_every_storage_mode() {
    use chrono::DateTime;
    use mastodon::app::lib::emoji_formatter::CustomEmoji;
    use mastodon::models::custom_emoji::CustomEmojiRow;

    let fixture = fixture();
    let routes = routes_from(&fixture);
    let epoch = DateTime::from_timestamp(0, 0).unwrap().naive_utc();

    let mut compared = 0usize;
    for (mode, rows) in fixture["emoji_map"].as_object().expect("emoji_map") {
        let options = resolved_options(&fixture, mode);
        let env = env_from(&fixture["modes"][mode]["env"]);
        let hosts = mastodon::config::Hosts::resolve(&env, RailsEnv::Test);
        let assets = AssetConfig {
            asset_host: None,
            relative_url_root: None,
            use_s3: hosts.use_s3,
            use_swift: hosts.use_swift,
        };

        for entry in rows.as_array().expect("rows") {
            let recorded = &entry["row"];
            let row = CustomEmojiRow {
                id: recorded["id"].as_i64().unwrap(),
                category_id: None,
                created_at: epoch,
                disabled: false,
                domain: recorded["domain"].as_str().map(str::to_owned),
                image_content_type: recorded["image_content_type"].as_str().map(str::to_owned),
                image_file_name: recorded["image_file_name"].as_str().map(str::to_owned),
                image_file_size: None,
                image_remote_url: None,
                image_storage_schema_version: recorded["image_storage_schema_version"]
                    .as_i64()
                    .map(|value| value as i32),
                image_updated_at: recorded["image_updated_at"]
                    .as_i64()
                    .map(|value| DateTime::from_timestamp(value, 0).unwrap().naive_utc()),
                shortcode: recorded["shortcode"].as_str().unwrap().to_owned(),
                updated_at: epoch,
                uri: None,
                visible_in_picker: true,
            };

            let label = entry["case"].as_str().unwrap();
            let resolved = CustomEmoji::from_record(&row, &options, &assets, &routes);
            assert_same(
                &entry["original"],
                resolved.as_ref().map(|emoji| emoji.original_url.clone()),
                &format!("{mode}/{label}: emoji_map original"),
            );
            assert_same(
                &entry["static"],
                resolved.as_ref().map(|emoji| emoji.static_url.clone()),
                &format!("{mode}/{label}: emoji_map static"),
            );
            if let Ok(emoji) = &resolved {
                assert_eq!(emoji.shortcode, row.shortcode);
            }
            compared += 2;
        }
    }
    assert!(compared >= 72, "compared only {compared}");
}

#[test]
fn use_storage_omits_azure_exactly_as_upstream_does() {
    let fixture = fixture();
    let mut azure_seen = false;
    for (mode, entry) in fixture["modes"].as_object().unwrap() {
        let env = env_from(&entry["env"]);
        let hosts = mastodon::config::Hosts::resolve(&env, RailsEnv::Test);
        let config = AssetConfig {
            asset_host: None,
            relative_url_root: None,
            use_s3: hosts.use_s3,
            use_swift: hosts.use_swift,
        };
        assert_eq!(
            config.use_storage(),
            entry["use_storage"].as_bool().unwrap(),
            "{mode}: use_storage?"
        );
        if mode.starts_with("azure") {
            azure_seen = true;
            assert!(!config.use_storage(), "{mode}: azure is not 'storage'");
        }
    }
    assert!(azure_seen);
}

#[test]
fn the_gem_defaults_are_the_ones_the_gem_ships() {
    let fixture = fixture();
    assert_eq!(
        paperclip::gem_default_options(),
        fixture["gem_defaults_full"],
    );
}

#[test]
fn the_initializer_produces_the_whole_option_hash_in_every_mode() {
    let fixture = fixture();
    let modes = fixture["modes"].as_object().expect("modes");
    assert!(modes.len() >= 12, "the matrix should cover every branch");

    for (mode, entry) in modes {
        let actual = paperclip::default_options(&env_from(&entry["env"]));
        let expected = &entry["default_options_full"];

        let actual_map = actual.as_object().expect("object");
        let expected_map = expected.as_object().expect("object");
        let mut missing: Vec<&String> = expected_map
            .keys()
            .filter(|key| !actual_map.contains_key(*key))
            .collect();
        let mut extra: Vec<&String> = actual_map
            .keys()
            .filter(|key| !expected_map.contains_key(*key))
            .collect();
        missing.sort();
        extra.sort();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{mode}: missing {missing:?}, extra {extra:?}"
        );

        for (key, value) in expected_map {
            assert_eq!(&actual_map[key], value, "{mode} option {key}");
        }
    }
}

#[test]
fn the_reduced_option_view_agrees_with_the_whole_hash() {
    let fixture = fixture();
    let rails_root = fixture["rails_root"].as_str().expect("rails_root");

    for (mode, entry) in fixture["modes"].as_object().expect("modes") {
        let env = env_from(&entry["env"]);
        let full = paperclip::default_options(&env);
        let reduced = paperclip::resolve(&env, RailsEnv::Test, rails_root);

        assert_eq!(
            full["use_timestamp"].as_bool(),
            Some(reduced.use_timestamp),
            "{mode}"
        );
        assert_eq!(
            full["escape_url"].as_bool(),
            Some(reduced.escape_url),
            "{mode}"
        );
        assert_eq!(
            full["default_url"].as_str(),
            Some(reduced.default_url.as_str()),
            "{mode}"
        );
        let storage = match reduced.storage {
            Storage::Filesystem => ":filesystem",
            Storage::S3 => ":s3",
            Storage::Fog => ":fog",
            Storage::Azure => ":azure",
        };
        assert_eq!(full["storage"].as_str(), Some(storage), "{mode}");
        assert_eq!(
            full["s3_host_alias"].as_str(),
            reduced.s3_host_alias.as_deref(),
            "{mode}"
        );
        assert_eq!(
            full["azure_host_alias"].as_str(),
            reduced.azure_host_alias.as_deref(),
            "{mode}"
        );
        assert_eq!(
            full["fog_host"].as_str(),
            reduced.fog_host.as_deref(),
            "{mode}"
        );
    }
}

#[test]
fn the_prepare_hook_and_adapter_registrations_match() {
    let fixture = fixture();
    let mappings = &fixture["paperclip_options"]["content_type_mappings"]["csv"];
    let recorded: Vec<&str> = mappings
        .as_array()
        .expect("csv mappings")
        .iter()
        .map(|value| value.as_str().expect("str"))
        .collect();
    assert_eq!(recorded, paperclip::CSV_CONTENT_TYPES);

    let adapters: Vec<&str> = fixture["io_adapters"]
        .as_array()
        .expect("io_adapters")
        .iter()
        .map(|value| value.as_str().expect("str"))
        .collect();
    assert_eq!(adapters, paperclip::IO_ADAPTERS);
    assert_eq!(
        &adapters[adapters.len() - 2..],
        [
            "Paperclip::DataUriAdapter",
            "Paperclip::ResponseWithLimitAdapter"
        ]
    );

    assert!(fixture["seahorse_defined"].as_bool().expect("seahorse"));
}
