use mastodon_streaming::env::Env;
use mastodon_streaming::redis::{config_from_env, RedisOptions, SentinelPort};
use serde_json::{json, Map, Value};

fn as_json(config: mastodon_streaming::redis::RedisConfiguration) -> Value {
    let mut root = Map::new();
    if let Some(url) = config.url {
        root.insert("url".to_owned(), Value::String(url));
    }

    let options = match config.options {
        RedisOptions::Url { family, .. } => json!({ "family": family }),
        RedisOptions::Direct(options) => {
            let mut value = Map::new();
            value.insert("host".to_owned(), json!(options.host));
            value.insert("port".to_owned(), json!(options.port));
            value.insert("db".to_owned(), json!(options.db));
            if let Some(username) = options.username {
                value.insert("username".to_owned(), json!(username));
            }
            if let Some(password) = options.password {
                value.insert("password".to_owned(), json!(password));
            }
            value.insert("family".to_owned(), json!(options.family));
            Value::Object(value)
        }
        RedisOptions::Sentinel(options) => {
            let sentinels: Vec<Value> = options
                .sentinels
                .into_iter()
                .map(|sentinel| {
                    let port = match sentinel.port {
                        SentinelPort::FromAddress(port) => json!(port),
                        SentinelPort::Inherited(port) => json!(port),
                    };
                    json!({ "host": sentinel.host, "port": port, "family": sentinel.family })
                })
                .collect();
            let mut value = Map::new();
            value.insert("db".to_owned(), json!(options.db));
            value.insert("name".to_owned(), json!(options.name));
            if let Some(username) = options.username {
                value.insert("username".to_owned(), json!(username));
            }
            if let Some(password) = options.password {
                value.insert("password".to_owned(), json!(password));
            }
            if let Some(username) = options.sentinel_username {
                value.insert("sentinelUsername".to_owned(), json!(username));
            }
            if let Some(password) = options.sentinel_password {
                value.insert("sentinelPassword".to_owned(), json!(password));
            }
            value.insert("sentinels".to_owned(), Value::Array(sentinels));
            value.insert("family".to_owned(), json!(options.family));
            Value::Object(value)
        }
    };
    root.insert("options".to_owned(), options);
    Value::Object(root)
}

#[test]
fn redis_configuration_matches_the_generated_javascript_fixture() {
    for line in include_str!("fixtures/redis.tsv").lines() {
        let (env, expected) = line.split_once('\t').unwrap();
        let env: Map<String, Value> = serde_json::from_str(env).unwrap();
        let env: Env = env
            .into_iter()
            .map(|(key, value)| (key, value.as_str().unwrap().to_owned()))
            .collect();
        let expected: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(as_json(config_from_env(&env).unwrap()), expected);
    }
}
