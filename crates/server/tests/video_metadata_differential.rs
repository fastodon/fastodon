use mastodon::app::lib::video_metadata::{parse, VideoMetadata};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/video_metadata.json")).expect("valid JSON")
}

fn opt_value(v: &Value) -> Option<Value> {
    match v {
        Value::Null => None,
        other => Some(other.clone()),
    }
}

fn frame_rate_string(m: &VideoMetadata, which: &str) -> Value {
    let r = if which == "frame_rate" {
        m.frame_rate
    } else {
        m.r_frame_rate
    };
    match r {
        None => Value::Null,
        Some(r) => serde_json::json!({"s": r.to_ruby_string(), "floor": r.floor()}),
    }
}

#[test]
fn parse_metadata_matches_ruby() {
    for case in fixture()["cases"].as_array().unwrap() {
        let label = case["label"].as_str().unwrap();
        let m = parse(case["body"].as_str().unwrap());

        assert_eq!(
            m.valid(),
            case["valid"].as_bool().unwrap(),
            "[{label}] valid"
        );

        let want_duration = case["duration"].as_f64();
        assert_eq!(m.duration, want_duration, "[{label}] duration");

        let want_bitrate = case["bitrate"].as_i64();
        assert_eq!(m.bitrate, want_bitrate, "[{label}] bitrate");

        for (field, got) in [
            ("video_codec", &m.video_codec),
            ("audio_codec", &m.audio_codec),
            ("colorspace", &m.colorspace),
            ("width", &m.width),
            ("height", &m.height),
        ] {
            assert_eq!(got, &opt_value(&case[field]), "[{label}] {field}");
        }

        assert_eq!(
            frame_rate_string(&m, "frame_rate"),
            case["frame_rate"],
            "[{label}] frame_rate"
        );
        assert_eq!(
            frame_rate_string(&m, "r_frame_rate"),
            case["r_frame_rate"],
            "[{label}] r_frame_rate"
        );
    }
}
