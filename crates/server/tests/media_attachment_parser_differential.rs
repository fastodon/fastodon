use mastodon::app::lib::activitypub_media_attachment_parser as m;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/media_attachment_parser.json")).expect("valid JSON")
}

fn expected(is_obj: bool, ruby: &Value) -> Option<Value> {
    if !is_obj || ruby.get("crash").is_some() {
        return None;
    }
    match &ruby["ok"] {
        Value::Null => None,
        v => Some(v.clone()),
    }
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 25);

    let (mut saw_thumb_crash, mut saw_bh_crash) = (false, false);
    let (mut saw_nonobject, mut saw_string_substring) = (false, false);

    for (i, case) in cases.iter().enumerate() {
        let json: Value = serde_json::from_str(case["json"].as_str().unwrap()).unwrap();
        let is_obj = case["json_is_object"].as_bool().unwrap();

        assert_eq!(
            m::remote_url(&json).map(Value::String),
            expected(is_obj, &case["remote_url"]),
            "case {i}: remote_url"
        );
        assert_eq!(
            m::thumbnail_remote_url(&json).map(Value::String),
            expected(is_obj, &case["thumbnail_remote_url"]),
            "case {i}: thumbnail_remote_url"
        );
        assert_eq!(
            m::description(&json).map(Value::String),
            expected(is_obj, &case["description"]),
            "case {i}: description"
        );
        assert_eq!(
            m::focus(&json).cloned(),
            expected(is_obj, &case["focus"]),
            "case {i}: focus"
        );
        assert_eq!(
            m::blurhash(&json).cloned(),
            expected(is_obj, &case["blurhash"]),
            "case {i}: blurhash"
        );
        assert_eq!(
            m::file_content_type(&json),
            expected(is_obj, &case["file_content_type"]),
            "case {i}: file_content_type"
        );

        if is_obj {
            saw_thumb_crash |= case["thumbnail_remote_url"].get("crash").is_some();
            saw_bh_crash |= case["blurhash"].get("crash").is_some();
        } else {
            saw_nonobject = true;
            let ru = &case["remote_url"];
            assert!(
                ru.get("crash").is_some() || ru["ok"].is_null(),
                "case {i}: non-object @json produced a present remote_url"
            );
            if case["description"].get("ok").map(|v| !v.is_null()) == Some(true) {
                saw_string_substring = true;
            }
        }
    }

    assert!(saw_thumb_crash, "no thumbnail crash in corpus");
    assert!(saw_bh_crash, "no blurhash crash in corpus");
    assert!(saw_nonobject, "no non-object @json in corpus");
    assert!(
        saw_string_substring,
        "no dead String#[] substring case in corpus"
    );
}
