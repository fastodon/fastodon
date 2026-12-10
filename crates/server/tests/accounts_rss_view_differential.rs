use std::collections::HashMap;

use mastodon::app::views::accounts::rss::{self, Feed, Media, Status};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/accounts_rss.json")).expect("fixture parses")
}

const HOST: &str = "https://cb6e6126.ngrok.io";

static FIRST_MEDIA: [Media<'static>; 2] = [
    Media {
        url: "https://cb6e6126.ngrok.io/system/media_attachments/files/000/000/041/original/image.png",
        content_type: Some("image/png"),
        size: Some(12),
        kind: "image",
        description: Some("Image"),
        thumbnail_url: "https://cb6e6126.ngrok.io/system/media_attachments/thumbnails/000/000/041/original/thumb.png",
    },
    AUDIO,
];

const AUDIO: Media<'static> = Media {
    url: "https://cb6e6126.ngrok.io/system/media_attachments/files/000/000/042/original/audio.ogg",
    content_type: Some("audio/ogg"),
    size: Some(34),
    kind: "audio",
    description: None,
    // Without a thumbnail, the file's small style.
    thumbnail_url:
        "https://cb6e6126.ngrok.io/system/media_attachments/files/000/000/042/small/audio.ogg",
};

static SECOND_MEDIA: [Media<'static>; 3] = [
    AUDIO,
    Media {
        url:
            "https://cb6e6126.ngrok.io/system/media_attachments/files/000/000/043/original/clip.mp4",
        content_type: Some("video/mp4"),
        size: Some(56),
        kind: "gifv",
        description: Some(""),
        // A video's small style is a PNG still.
        thumbnail_url:
            "https://cb6e6126.ngrok.io/system/media_attachments/files/000/000/043/small/clip.png",
    },
    // Nil content type and size are written empty; a blank description is left out.
    Media {
        url:
            "https://cb6e6126.ngrok.io/system/media_attachments/files/000/000/044/original/bare.png",
        content_type: None,
        size: None,
        kind: "image",
        description: Some("  "),
        thumbnail_url:
            "https://cb6e6126.ngrok.io/system/media_attachments/files/000/000/044/small/bare.png",
    },
];

static ITEMS: [Status<'static>; 2] = [
    Status {
        url: "https://cb6e6126.ngrok.io/@alice/52",
        created_at: 1_767_323_045,
        content: "<p>First</p>",
        sensitive: true,
        media: &FIRST_MEDIA,
        tags: &["One"],
    },
    Status {
        url: "https://cb6e6126.ngrok.io/@alice/51",
        created_at: 1_767_232_984,
        content: "<p>Second</p>",
        sensitive: false,
        media: &SECOND_MEDIA,
        tags: &["Two"],
    },
];

#[test]
fn the_account_rss_view_matches_the_ruby_template() {
    let cases = oracle();
    let link = format!("{HOST}/@alice");
    let avatar_url = format!("{HOST}/avatars/original/missing.png");
    let description = "Public posts from @alice@cb6e6126.ngrok.io";
    assert_eq!(
        rss::render(&Feed {
            title: "alice",
            description,
            link: &link,
            avatar_url: &avatar_url,
            generator: "Mastodon v5.0.0",
            statuses: &[],
        })
        .unwrap(),
        cases["empty"]
    );

    assert_eq!(
        rss::render(&Feed {
            title: "Alice",
            description,
            link: &link,
            avatar_url: &avatar_url,
            generator: "Mastodon v5.0.0",
            statuses: &ITEMS,
        })
        .unwrap(),
        cases["full"]
    );
    let tagged = [Status {
        url: ITEMS[1].url,
        created_at: ITEMS[1].created_at,
        content: ITEMS[1].content,
        sensitive: ITEMS[1].sensitive,
        media: &SECOND_MEDIA,
        tags: ITEMS[1].tags,
    }];
    let tagged_link = format!("{HOST}/@alice/tagged/rust");
    assert_eq!(
        rss::render(&Feed {
            title: "Alice",
            description,
            link: &tagged_link,
            avatar_url: &avatar_url,
            generator: "Mastodon v5.0.0",
            statuses: &tagged,
        })
        .unwrap(),
        cases["tagged"]
    );
}
