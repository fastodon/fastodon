use mastodon::app::helpers::routing_helper::{self, AssetConfig, Error};
use mastodon::vendor::vite_ruby::{self, EntryType};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/vite_manifest.json")).expect("fixture")
}

fn assert_same(recorded: &Value, actual: Result<String, Error>, label: &str) {
    match (recorded.get("value").and_then(Value::as_str), actual) {
        (Some(expected), Ok(actual)) => assert_eq!(actual, expected, "{label}"),
        (None, Err(_)) => {}
        (Some(expected), Err(error)) => {
            panic!("{label}: upstream produced {expected:?}, port failed with {error:?}")
        }
        (None, Ok(actual)) => panic!(
            "{label}: upstream raised {:?}, port produced {actual:?}",
            recorded.get("raise")
        ),
    }
}

#[test]
fn the_frontend_asset_helpers_match_vite_ruby() {
    let fixture = fixture();
    let raw_config = &fixture["config"];
    let vite = vite_ruby::Config {
        source_code_dir: raw_config["source_code_dir"].as_str().unwrap().to_owned(),
        entrypoints_dir: raw_config["entrypoints_dir"].as_str().unwrap().to_owned(),
        public_dir: raw_config["public_dir"].as_str().unwrap().to_owned(),
        public_output_dir: raw_config["public_output_dir"].as_str().unwrap().to_owned(),
        root: raw_config["root"].as_str().unwrap().to_owned(),
        asset_host: raw_config["asset_host"].as_str().map(str::to_owned),
        base: raw_config["base"].as_str().unwrap().to_owned(),
        mode: "production".to_owned(),
        auto_build: false,
        build_command: vite_ruby::DEFAULT_BUILD_COMMAND.to_owned(),
    };

    let raw_manifest = serde_json::to_string(&fixture["manifest"]).expect("manifest");
    let manifest = vite_ruby::Manifest::load(&vite, &[&raw_manifest]);

    assert!(
        !fixture["dev_server_running"].as_bool().unwrap(),
        "the fixture was generated with no dev server"
    );

    let root_url = fixture["root_url"].as_str().unwrap();
    let (scheme, rest) = root_url.split_once("://").unwrap();
    let routes =
        mastodon::config::routes::Routes::new(rest.trim_end_matches('/'), scheme == "https");
    let assets = AssetConfig {
        asset_host: None,
        relative_url_root: None,
        use_s3: false,
        use_swift: false,
    };

    let mut resolved = 0usize;
    let mut rejected = 0usize;

    for case in fixture["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().unwrap();
        let entry_type = case["type"].as_str().map(|value| match value {
            "javascript" => EntryType::Javascript,
            "stylesheet" => EntryType::Stylesheet,
            "typescript" => EntryType::Typescript,
            other => panic!("unexpected type {other}"),
        });

        match case["entry_name"].get("value").and_then(Value::as_str) {
            Some(expected) => assert_eq!(
                vite_ruby::resolve_entry_name(&vite, name, entry_type).as_deref(),
                Ok(expected),
                "resolve_entry_name({name:?})"
            ),
            None => assert!(
                vite_ruby::resolve_entry_name(&vite, name, entry_type).is_err(),
                "resolve_entry_name({name:?}) should fail"
            ),
        }

        assert_same(
            &case["path_for"],
            manifest
                .path_for(&vite, name, entry_type)
                .map_err(Error::Vite),
            &format!("path_for({name:?})"),
        );
        assert_same(
            &case["asset_path"],
            routing_helper::frontend_asset_path(name, entry_type, &vite, &manifest, &assets),
            &format!("frontend_asset_path({name:?})"),
        );
        assert_same(
            &case["asset_url"],
            routing_helper::frontend_asset_url(
                name, entry_type, &vite, &manifest, &assets, &routes,
            ),
            &format!("frontend_asset_url({name:?})"),
        );

        if case["path_for"].get("value").is_some() {
            resolved += 1;
        } else {
            rejected += 1;
        }
    }

    assert!(resolved >= 7, "only {resolved} names resolved");
    assert!(rejected >= 4, "only {rejected} names were rejected");
}
