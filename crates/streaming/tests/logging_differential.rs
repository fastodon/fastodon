use mastodon_streaming::env::Env;
use mastodon_streaming::logging::resolve_log_level;
use serde_json::{Map, Value};

#[test]
fn log_level_resolution_matches_the_generated_javascript_fixture() {
    for line in include_str!("fixtures/logging.tsv").lines() {
        let mut columns = line.split('\t');
        let env: Map<String, Value> = serde_json::from_str(columns.next().unwrap()).unwrap();
        let environment = columns.next().unwrap();
        let expected = columns.next().unwrap();
        let env: Env = env
            .into_iter()
            .map(|(key, value)| (key, value.as_str().unwrap().to_owned()))
            .collect();
        assert_eq!(environment, "production");
        assert_eq!(resolve_log_level(&env).label(), expected);
    }
}
