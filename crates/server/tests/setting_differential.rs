use mastodon::config::env::RailsEnv;
use mastodon::models::setting;
use mastodon::vendor::psych::{self, Value};
use redis::aio::ConnectionManager;
use serde_json::Value as Json;
use sqlx::PgPool;

const FIXTURE: &str = include_str!("fixtures/setting.json");
const SETTINGS_YML: &str = include_str!("fixtures/settings.yml");

fn fixture() -> Json {
    serde_json::from_str(FIXTURE).expect("the setting fixture parses")
}

fn expect(document: &Json, key: &str) -> Json {
    document
        .get(key)
        .unwrap_or_else(|| panic!("the fixture carries {key}"))
        .clone()
}

fn same(value: &Value, document: &Json) -> bool {
    psych::to_tagged_json(value) == *document
}

fn tagged(document: &Json) -> Value {
    psych::from_tagged_json(document).expect("the fixture tag decodes")
}

fn defaults() -> Value {
    setting::default_settings(SETTINGS_YML, RailsEnv::Test).expect("settings.yml loads")
}

#[test]
fn the_fixture_reads_the_same_settings_file_ruby_did() {
    let document = fixture();
    let digest = openssl::hash::hash(
        openssl::hash::MessageDigest::sha256(),
        SETTINGS_YML.as_bytes(),
    )
    .expect("SHA-256 is available");
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
        Json::String(hex),
        expect(&document, "settings_yml_sha256"),
        "config/settings.yml moved since the fixture was generated"
    );
}

#[test]
fn default_settings_match_per_environment() {
    let document = fixture();
    let by_env = expect(&document, "default_settings_by_env");
    for (name, env) in [
        ("test", RailsEnv::Test),
        ("production", RailsEnv::Production),
    ] {
        let expected = tagged(by_env.get(name).expect("the environment is recorded"));
        let loaded = setting::default_settings(SETTINGS_YML, env).expect("settings.yml loads");
        assert_eq!(loaded, expected, "default_settings for {name}");
    }
    assert_eq!(tagged(&expect(&document, "default_settings")), defaults());
}

#[test]
fn the_cache_prefix_is_the_md5_of_the_inspected_defaults() {
    let document = fixture();
    let rendered = psych::inspect(&defaults());
    assert_eq!(
        Json::String(rendered),
        expect(&document, "default_settings_to_s")
    );
    let prefix = setting::cache_prefix_by_startup(&defaults());
    assert_eq!(
        Json::String(prefix.clone()),
        expect(&document, "cache_prefix_by_startup")
    );
    let keys = expect(&document, "cache_keys");
    for (var, expected) in keys.as_object().expect("cache_keys is an object") {
        assert_eq!(
            &Json::String(setting::cache_key(&prefix, var)),
            expected,
            "cache_key({var})"
        );
    }
}

#[test]
fn string_inspect_matches_ruby() {
    let document = fixture();
    let rows = expect(&document, "inspects");
    let rows = rows.as_array().expect("inspects is an array");
    assert!(!rows.is_empty());
    for row in rows {
        let input = tagged(row.get("input").expect("row has an input"));
        let expected = row
            .get("inspect")
            .and_then(Json::as_str)
            .expect("row has an inspect");
        assert_eq!(psych::inspect(&input), expected, "inspect of {input:?}");
    }
}

#[test]
fn hash_to_s_matches_ruby() {
    let document = fixture();
    let rows = expect(&document, "hash_to_s");
    let rows = rows.as_array().expect("hash_to_s is an array");
    assert!(!rows.is_empty());
    for row in rows {
        let input = tagged(row.get("input").expect("row has an input"));
        let expected = row
            .get("to_s")
            .and_then(Json::as_str)
            .expect("row has a to_s");
        assert_eq!(psych::inspect(&input), expected, "to_s of {input:?}");
    }
}

#[test]
fn to_yaml_matches_psych_byte_for_byte() {
    let document = fixture();
    let rows = expect(&document, "dumps");
    let rows = rows.as_array().expect("dumps is an array");
    assert!(rows.len() > 100);
    for row in rows {
        let input = tagged(row.get("input").expect("row has an input"));
        let expected = row
            .get("yaml")
            .and_then(Json::as_str)
            .expect("row has a yaml");
        let dumped = psych::dump(&input).expect("the value dumps");
        assert_eq!(dumped, expected, "to_yaml of {input:?}");
    }
}

#[test]
fn safe_load_matches_psych() {
    let document = fixture();
    let rows = expect(&document, "loads");
    let rows = rows.as_array().expect("loads is an array");
    assert!(rows.len() > 40);
    for row in rows {
        let source = row
            .get("yaml")
            .and_then(Json::as_str)
            .expect("row has a yaml");
        for (field, aliases) in [("safe_load", false), ("safe_load_aliases", true)] {
            let expected = row.get(field).expect("row has the load result");
            let loaded = psych::safe_load(source, &setting::PERMITTED_CLASSES, &[], aliases);
            assert_load(source, field, expected, loaded);
        }
    }
}

fn assert_load(source: &str, field: &str, expected: &Json, loaded: psych::Result<Option<Value>>) {
    let ok = expected
        .get("ok")
        .and_then(Json::as_bool)
        .expect("the result records ok");
    match (ok, loaded) {
        (true, Ok(value)) => {
            let value = value.unwrap_or(Value::Null);
            let expected = expected.get("value").expect("a successful row has a value");
            assert!(
                same(&value, expected),
                "{field} of {source:?}: {value:?} != {expected}"
            );
        }
        (false, Err(error)) => {
            assert_eq!(
                error.ruby_class(),
                expected
                    .get("error")
                    .and_then(Json::as_str)
                    .expect("a failing row names the class"),
                "{field} error class of {source:?}"
            );
            assert_eq!(
                error.message(),
                expected
                    .get("message")
                    .and_then(Json::as_str)
                    .expect("a failing row carries the message"),
                "{field} error message of {source:?}"
            );
        }
        (true, Err(error)) => panic!("{field} of {source:?} failed with {error}"),
        (false, Ok(value)) => panic!("{field} of {source:?} unexpectedly returned {value:?}"),
    }
}

#[test]
fn the_value_reader_matches_the_model() {
    let document = fixture();
    let rows = expect(&document, "column_reads");
    let rows = rows.as_array().expect("column_reads is an array");
    assert!(rows.len() > 40);
    for row in rows {
        let column = row.get("column").expect("row has a column");
        let column = match column {
            Json::Null => None,
            Json::String(text) => Some(text.as_str()),
            other => panic!("unexpected column {other:?}"),
        };
        let expected = row.get("read").expect("row has a read");
        let read = setting::decode_column(column);
        let ok = expected
            .get("ok")
            .and_then(Json::as_bool)
            .expect("the result records ok");
        match (ok, read) {
            (true, Ok(value)) => {
                let expected = expected.get("value").expect("a successful row has a value");
                assert!(
                    same(&value, expected),
                    "value of {column:?}: {value:?} != {expected}"
                );
            }
            (false, Err(error)) => assert_eq!(
                error.to_string(),
                expected
                    .get("message")
                    .and_then(Json::as_str)
                    .expect("a failing row carries the message"),
                "value error of {column:?}"
            ),
            (true, Err(error)) => panic!("value of {column:?} failed with {error}"),
            (false, Ok(value)) => panic!("value of {column:?} unexpectedly returned {value:?}"),
        }
    }
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

#[tokio::test]
async fn writes_reads_and_defaults_match_the_model() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let document = fixture();
    let defaults = defaults();
    let prefix = setting::cache_prefix_by_startup(&defaults);
    let rows = expect(&document, "db");
    let rows = rows.as_array().expect("db is an array").clone();

    let vars: Vec<String> = rows
        .iter()
        .map(|row| {
            row.get("var")
                .and_then(Json::as_str)
                .expect("row names a var")
                .to_owned()
        })
        .collect();
    for var in &vars {
        setting::destroy(&pool, &mut redis, &prefix, var)
            .await
            .expect("the probe row is removed");
    }

    for row in &rows {
        let var = row
            .get("var")
            .and_then(Json::as_str)
            .expect("row has a var");
        let assigned = tagged(row.get("assigned").expect("row has an assigned value"));
        let written = setting::write(&pool, &mut redis, &prefix, var, &assigned)
            .await
            .expect("the setting writes");
        assert_eq!(
            written.value.as_deref(),
            row.get("column").and_then(Json::as_str),
            "stored column for {var}"
        );
        assert_eq!(
            written.value().expect("the column decodes"),
            tagged(row.get("reader").expect("row has a reader")),
            "reader for {var}"
        );
        assert_eq!(
            written.cache_key(&prefix),
            row.get("cache_key")
                .and_then(Json::as_str)
                .expect("row has a cache key"),
            "cache key for {var}"
        );
        let cached = mastodon::config::cache::read(&mut redis, &written.cache_key(&prefix))
            .await
            .expect("the cache reads")
            .expect("the write rewrote the cache");
        assert_eq!(
            psych::from_tagged_json(&cached).expect("the cached entry decodes"),
            tagged(row.get("cached").expect("row has a cached value")),
            "cached value for {var}"
        );
        assert_eq!(
            setting::read(&pool, &mut redis, &prefix, &defaults, var)
                .await
                .expect("the setting reads"),
            tagged(row.get("lookup").expect("row has a lookup")),
            "lookup for {var}"
        );
    }

    for var in &vars {
        setting::destroy(&pool, &mut redis, &prefix, var)
            .await
            .expect("the probe row is removed");
    }

    let after = expect(&document, "after_destroy");
    for (var, expected) in after.as_object().expect("after_destroy is an object") {
        assert_eq!(
            setting::read(&pool, &mut redis, &prefix, &defaults, var)
                .await
                .expect("the setting reads"),
            tagged(expected),
            "default after destroy for {var}"
        );
        setting::destroy(&pool, &mut redis, &prefix, var)
            .await
            .expect("the probe row is removed");
    }

    assert_eq!(
        setting::read(
            &pool,
            &mut redis,
            &prefix,
            &defaults,
            "site_short_description"
        )
        .await
        .expect("the setting reads"),
        tagged(&expect(&document, "unset_default")),
    );
}
