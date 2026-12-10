use serde_json::Value;

use crate::app::helpers::application_helper::opengraph;
use crate::app::helpers::media_player_helper::{
    media_player_card_type, PLAYER_HEIGHT, PLAYER_WIDTH,
};
use crate::error::AppResult;
use crate::models::media_attachment::file_meta_dig;
use crate::vendor::action_view::{self, AttrValue};
use crate::vendor::active_model::json_to_s;
use crate::vendor::ruby_string::is_blank;

pub struct Show<'a> {
    pub noindex: bool,
    pub seo_schema: Option<&'a str>,
    pub oembed_url: &'a str,
    pub actor_url: &'a str,
    pub site_title: &'a str,
    pub og_title: &'a str,
    pub status_url: &'a str,
    pub published: &'a str,
    pub language: Option<&'a str>,
    pub profile_username: &'a str,
    pub description: &'a str,
    pub sensitive: bool,
    pub preview_sensitive_media: bool,
    pub avatar_url: &'a str,
    pub media: &'a [Media<'a>],
}

pub struct Media<'a> {
    pub kind: &'a str,
    /// `full_asset_url(media.file.url(:original))`.
    pub original_url: &'a str,
    /// `full_asset_url(media.file.url(:small))`.
    pub small_url: &'a str,
    /// `media.file_content_type`, nil when unset.
    pub content_type: Option<&'a str>,
    /// `media.file.meta`: the `file_meta` column, null when unset.
    pub meta: &'a Value,
    pub description: Option<&'a str>,
    /// `player_medium_url(media)`.
    pub player_url: &'a str,
}

pub fn header_tags(view: &Show<'_>) -> AppResult<String> {
    let mut tags = Vec::new();
    if view.noindex {
        tags.push(action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str("noindex, noarchive")),
                ("name".to_owned(), AttrValue::str("robots")),
            ],
        ));
    } else if let Some(schema) = view.seo_schema {
        tags.push(schema.to_owned());
    }
    tags.push(action_view::void(
        "link",
        &[
            ("href".to_owned(), AttrValue::str(view.oembed_url)),
            ("rel".to_owned(), AttrValue::str("alternate")),
            ("type".to_owned(), AttrValue::str("application/json+oembed")),
        ],
    ));
    for content_type in [
        "application/activity+json",
        "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
    ] {
        tags.push(action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(view.actor_url)),
                ("rel".to_owned(), AttrValue::str("alternate")),
                ("type".to_owned(), AttrValue::str(content_type)),
            ],
        ));
    }
    tags.extend([
        opengraph("og:site_name", view.site_title),
        opengraph("og:type", "article"),
        opengraph("og:title", view.og_title),
        opengraph("og:url", view.status_url),
        opengraph("og:published_time", view.published),
    ]);
    if let Some(language) = view.language.filter(|value| !is_blank(value)) {
        tags.push(opengraph("og:locale", language));
    }
    tags.extend([
        opengraph("profile:username", view.profile_username),
        action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str(view.description)),
                ("name".to_owned(), AttrValue::str("description")),
            ],
        ),
        opengraph("og:description", view.description),
    ]);
    og_image(&mut tags, view)?;
    Ok(format!("{}\n\n", tags.join("\n")))
}

/// `statuses/_og_image`.
fn og_image(tags: &mut Vec<String>, view: &Show<'_>) -> AppResult<()> {
    // `non_sensitive_with_media? || (with_media? && Setting.preview_sensitive_media)`
    if view.media.is_empty() || (view.sensitive && !view.preview_sensitive_media) {
        tags.push(opengraph("twitter:card", "summary"));
        return Ok(());
    }
    for media in view.media {
        match media.kind {
            "image" => {
                tags.push(opengraph("og:image", media.original_url));
                tags.push(opengraph_value(
                    "og:image:type",
                    &json_str(media.content_type),
                ));
                if !media.meta.is_null() {
                    push_dimensions(
                        tags,
                        media.meta,
                        "original",
                        ["og:image:width", "og:image:height"],
                    )?;
                }
                if let Some(description) = media.description.filter(|value| !is_blank(value)) {
                    tags.push(opengraph("og:image:alt", description));
                }
            }
            "video" | "gifv" => {
                let content_type = json_str(media.content_type);
                tags.push(opengraph("og:image", media.small_url));
                tags.push(opengraph("og:image:type", "image/png"));
                if !media.meta.is_null() {
                    push_dimensions(
                        tags,
                        media.meta,
                        "small",
                        ["og:image:width", "og:image:height"],
                    )?;
                }
                tags.push(opengraph("og:video", media.original_url));
                tags.push(opengraph("og:video:secure_url", media.original_url));
                tags.push(opengraph_value("og:video:type", &content_type));
                tags.push(opengraph("twitter:player", media.player_url));
                tags.push(opengraph("twitter:player:stream", media.original_url));
                tags.push(opengraph_value(
                    "twitter:player:stream:content_type",
                    &content_type,
                ));
                if !media.meta.is_null() {
                    push_dimensions(
                        tags,
                        media.meta,
                        "original",
                        ["og:video:width", "og:video:height"],
                    )?;
                    push_dimensions(
                        tags,
                        media.meta,
                        "original",
                        ["twitter:player:width", "twitter:player:height"],
                    )?;
                }
            }
            "audio" => {
                let content_type = json_str(media.content_type);
                tags.push(opengraph("og:image", view.avatar_url));
                tags.push(opengraph("og:image:width", "400"));
                tags.push(opengraph("og:image:height", "400"));
                tags.push(opengraph("og:audio", media.original_url));
                tags.push(opengraph("og:audio:secure_url", media.original_url));
                tags.push(opengraph_value("og:audio:type", &content_type));
                tags.push(opengraph("twitter:player", media.player_url));
                tags.push(opengraph("twitter:player:stream", media.original_url));
                tags.push(opengraph_value(
                    "twitter:player:stream:content_type",
                    &content_type,
                ));
                tags.push(opengraph("twitter:player:width", &PLAYER_WIDTH.to_string()));
                tags.push(opengraph(
                    "twitter:player:height",
                    &PLAYER_HEIGHT.to_string(),
                ));
            }
            _ => {}
        }
    }
    tags.push(opengraph(
        "twitter:card",
        media_player_card_type(view.media.iter().map(|media| media.kind)),
    ));
    Ok(())
}

/// `Array#join(' ')`, which joins nested arrays the same way.
fn join(items: &[Value]) -> String {
    items
        .iter()
        .map(|item| match item {
            Value::Array(nested) => join(nested),
            item => json_to_s(item),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn json_str(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |value| Value::String(value.to_owned()))
}

/// The width then height tags of `file.meta.dig(style, ...)`.
fn push_dimensions(
    tags: &mut Vec<String>,
    meta: &Value,
    style: &str,
    [width, height]: [&str; 2],
) -> AppResult<()> {
    tags.push(opengraph_value(
        width,
        &file_meta_dig(meta, style, "width")?,
    ));
    tags.push(opengraph_value(
        height,
        &file_meta_dig(meta, style, "height")?,
    ));
    Ok(())
}

/// `opengraph(property, value)` of any value: `tag.meta` leaves out a nil `content`, joins an
/// Array with spaces and writes anything else with `to_s`.
fn opengraph_value(property: &str, value: &Value) -> String {
    let content = match value {
        Value::Null => AttrValue::Nil,
        Value::Array(items) => AttrValue::str(join(items)),
        value => AttrValue::str(json_to_s(value)),
    };
    action_view::void(
        "meta",
        &[
            ("content".to_owned(), content),
            ("property".to_owned(), AttrValue::str(property)),
        ],
    )
}
