use std::collections::HashMap;

use mastodon::app::views::statuses::show::{self, Media, Show};
use serde_json::{json, Value};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/statuses_view.json")).expect("fixture parses")
}

const HOST: &str = "https://cb6e6126.ngrok.io";

fn file_url(id: u32, style: &str, name: &str) -> String {
    format!("{HOST}/system/media_attachments/files/000/000/{id:03}/{style}/{name}")
}

struct Attachment {
    kind: &'static str,
    original_url: String,
    small_url: String,
    content_type: Option<String>,
    meta: Value,
    description: Option<&'static str>,
    player_url: String,
}

fn attachment(id: u32, kind: &'static str, name: &str) -> Attachment {
    Attachment {
        kind,
        original_url: file_url(id, "original", name),
        small_url: file_url(id, "small", name),
        content_type: Some(format!("{kind}/test")),
        meta: json!({
            "original": { "width": 640, "height": 360 },
            "small": { "width": 320, "height": 180 },
        }),
        description: None,
        player_url: format!("{HOST}/media/{id}/player"),
    }
}

fn media(attachments: &[Attachment]) -> Vec<Media<'_>> {
    attachments
        .iter()
        .map(|attachment| Media {
            kind: attachment.kind,
            original_url: &attachment.original_url,
            small_url: &attachment.small_url,
            content_type: attachment.content_type.as_deref(),
            meta: &attachment.meta,
            description: attachment.description,
            player_url: &attachment.player_url,
        })
        .collect()
}

fn render(media: &[Media<'_>], sensitive: bool, preview_sensitive_media: bool) -> String {
    show::header_tags(&Show {
        noindex: false,
        seo_schema: None,
        oembed_url: "https://example.test/oembed",
        actor_url: "https://example.test/users/alice/statuses/1",
        site_title: "Mastodon",
        og_title: "Alice (@alice@example.test)",
        status_url: "https://example.test/@alice/1",
        published: "2024-01-01T00:00:00Z",
        language: None,
        profile_username: "alice@example.test",
        description: "Hello",
        sensitive,
        preview_sensitive_media,
        avatar_url: "https://cb6e6126.ngrok.io/avatars/original/missing.png",
        media,
    })
    .expect("og tags render")
}

#[test]
fn status_open_graph_media_matches_the_haml_oracle() {
    let cases = oracle();
    let image = [Attachment {
        description: Some("Alt text"),
        ..attachment(11, "image", "image.png")
    }];
    let players = [
        attachment(12, "video", "video.mp4"),
        attachment(13, "gifv", "gifv.mp4"),
        attachment(14, "audio", "audio.mp3"),
    ];
    let hidden = [attachment(15, "image", "hidden.png")];
    let shown = [attachment(16, "image", "shown.png")];
    let sparse = [
        Attachment {
            content_type: None,
            description: Some("  "),
            meta: Value::Null,
            ..attachment(17, "image", "bare.png")
        },
        Attachment {
            meta: json!({ "original": { "width": 10 } }),
            ..attachment(18, "image", "partial.png")
        },
        Attachment {
            meta: Value::Null,
            ..attachment(19, "video", "bare.mp4")
        },
        Attachment {
            meta: json!({ "small": { "height": "7" } }),
            ..attachment(20, "gifv", "partial.mp4")
        },
    ];
    let unknown = [attachment(21, "unknown", "other.bin")];
    for (name, attachments, sensitive, preview) in [
        ("image", &image[..], false, false),
        ("players", &players[..], false, false),
        ("sensitive_hidden", &hidden[..], true, false),
        ("sensitive_previewed", &shown[..], true, true),
        ("sparse", &sparse[..], false, false),
        ("unknown_only", &unknown[..], false, false),
    ] {
        let rendered = render(&media(attachments), sensitive, preview);
        assert!(
            rendered.ends_with(&format!("{}\n", cases[name])),
            "{name}:\n{rendered}\n---\n{}",
            cases[name]
        );
    }
    assert_eq!(cases.len(), 6, "a case was added or removed");
}
