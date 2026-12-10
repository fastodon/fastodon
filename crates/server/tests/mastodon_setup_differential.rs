use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    input: String,
    output: String,
}

#[test]
fn dotenv_escaping_matches_the_ruby_setup_task() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("fixtures/mastodon_setup.json")).expect("fixture parses");
    for case in cases {
        assert_eq!(
            mastodon::support::mastodon::setup::dotenv_escape(&case.input),
            case.output,
            "{}",
            case.input
        );
    }
}
