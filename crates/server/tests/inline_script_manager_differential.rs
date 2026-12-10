use mastodon::app::lib::inline_script_manager::InlineScriptManager;
use serde_json::Value;

#[test]
fn the_shipped_inline_scripts_match_the_rails_digest() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/inline_script_manager.json")).expect("fixture");
    let scripts = fixture.as_object().expect("scripts by name");
    assert!(!scripts.is_empty(), "no inline scripts in the fixture");

    let manager = InlineScriptManager::new();
    for (name, expected) in scripts {
        let entry = manager
            .file(name)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(
            entry.contents,
            expected["contents"].as_str().expect("contents"),
            "{name}"
        );
        assert_eq!(
            entry.digest,
            expected["digest"].as_str().expect("digest"),
            "{name}"
        );
        assert_eq!(manager.file(name).unwrap(), entry, "{name} is cached");
    }

    assert!(manager.file("does-not-exist.js").is_err());
}
