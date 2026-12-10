use serde_json::{json, Value};

use crate::app::helpers::media_player_helper::{PLAYER_HEIGHT, PLAYER_WIDTH};
use crate::app::helpers::react_component_helper::react_component;

pub const BODY_CLASSES: &str = "player";

pub struct Player<'a> {
    pub kind: Kind,
    pub description: Option<&'a str>,
    pub blurhash: Option<&'a str>,
    pub meta: &'a Value,
    pub serialized: &'a Value,
    pub original_url: &'a str,
    pub small_url: &'a str,
    pub thumbnail_url: Option<&'a str>,
    pub avatar_static_url: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Gifv,
    Audio,
    Other,
}

pub fn header_tags(initial_state: &str, public_tag: &str) -> String {
    format!("{initial_state}\n{public_tag}\n")
}

fn dig<'a>(meta: &'a Value, outer: &str, inner: &str) -> &'a Value {
    meta.get(outer)
        .and_then(|value| value.get(inner))
        .unwrap_or(&Value::Null)
}

fn source(tag: &str, attributes: &str, src: &str) -> String {
    format!(
        "<{tag}{attributes}>\n<source src=\"{}\">\n</{tag}>\n",
        crate::vendor::action_view::escape_once_html(src)
    )
}

pub fn render(view: &Player<'_>) -> String {
    let preview = view.thumbnail_url.unwrap_or(view.small_url);
    let poster = view.thumbnail_url.unwrap_or(view.avatar_static_url);

    match view.kind {
        Kind::Video => react_component(
            "video",
            &json!({
                "alt": view.description,
                "blurhash": view.blurhash,
                "detailed": true,
                "editable": true,
                "frameRate": dig(view.meta, "original", "frame_rate"),
                "height": PLAYER_HEIGHT,
                "inline": true,
                "media": [view.serialized],
                "preview": preview,
                "src": view.original_url,
                "width": PLAYER_WIDTH,
            }),
            Some(&source(
                "video",
                " controls=\"controls\"",
                view.original_url,
            )),
        ),
        Kind::Gifv => react_component(
            "media_gallery",
            &json!({
                "autoplay": true,
                "height": PLAYER_HEIGHT,
                "media": [view.serialized],
                "standalone": true,
            }),
            Some(&source(
                "video",
                " autoplay=\"autoplay\" loop=\"loop\" muted=\"muted\"",
                view.original_url,
            )),
        ),
        Kind::Audio => react_component(
            "audio",
            &json!({
                "accentColor": dig(view.meta, "colors", "accent"),
                "alt": view.description,
                "backgroundColor": dig(view.meta, "colors", "background"),
                "duration": dig(view.meta, "original", "duration"),
                "foregroundColor": dig(view.meta, "colors", "foreground"),
                "fullscreen": true,
                "height": PLAYER_HEIGHT,
                "poster": poster,
                "src": view.original_url,
                "width": PLAYER_WIDTH,
            }),
            Some(&source(
                "audio",
                " controls=\"controls\"",
                view.original_url,
            )),
        ),
        Kind::Other => String::new(),
    }
}
