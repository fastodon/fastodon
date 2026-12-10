use std::collections::HashMap;

use mastodon::app::views::media::player::{self, Kind, Player};
use serde_json::json;

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/media_player.json")).expect("fixture parses")
}

const INITIAL_STATE: &str = "<script id=\"initial-state\" type=\"application/json\">STATE</script>";
const PUBLIC_TAG: &str = "<script src=\"/packs/public.tsx\"></script>";

const UPSTREAM_DURATION: &str = "&quot;duration&quot;:null";
const FIXED_DURATION: &str = "&quot;duration&quot;:12.5";

fn meta() -> serde_json::Value {
    json!({
        "original": { "frame_rate": "30/1", "duration": 12.5 },
        "colors": { "accent": "#aabbcc", "background": "#112233", "foreground": "#ffffff" },
    })
}

fn page(kind: Kind, thumbnail: Option<&str>, serialized: &serde_json::Value) -> String {
    player::render(&Player {
        kind,
        description: Some("A description"),
        blurhash: Some("blurhash1"),
        meta: &meta(),
        serialized,
        original_url: "/media/original.mp4",
        small_url: "/media/small.png",
        thumbnail_url: thumbnail,
        avatar_static_url: "/avatars/original.png",
    })
}

#[test]
fn the_media_player_matches_the_haml_oracle() {
    let cases = oracle();

    for (name, kind, thumbnail, type_name) in [
        ("video", Kind::Video, None, "video"),
        (
            "video_thumbnail",
            Kind::Video,
            Some("/media/thumb.png"),
            "video",
        ),
        ("gifv", Kind::Gifv, None, "gifv"),
        ("audio", Kind::Audio, None, "audio"),
        (
            "audio_thumbnail",
            Kind::Audio,
            Some("/media/thumb.png"),
            "audio",
        ),
    ] {
        let serialized = json!({ "id": "1", "type": type_name });
        let expected = cases[name].replace(UPSTREAM_DURATION, FIXED_DURATION);
        assert_eq!(page(kind, thumbnail, &serialized), expected, "{name}");
        assert_eq!(
            player::header_tags(INITIAL_STATE, PUBLIC_TAG),
            cases[&format!("{name}_header_tags")],
            "{name} header tags"
        );
        assert_eq!(player::BODY_CLASSES, cases[&format!("{name}_body_classes")]);
    }
}
