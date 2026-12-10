use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use crate::app::lib::text_formatter::SafeHtml;
use crate::vendor::html5_serialize::{serialize, Dom};

fn is_disallowed_bounding(c: char) -> bool {
    crate::vendor::posix::is_alnum(c) || c == ':'
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomEmoji {
    pub shortcode: String,
    pub original_url: String,
    pub static_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapError {
    Attachment(crate::support::paperclip::attachment::Error),
    Asset(crate::app::helpers::routing_helper::Error),
}

impl CustomEmoji {
    pub fn from_record(
        row: &crate::models::custom_emoji::CustomEmojiRow,
        options: &crate::support::paperclip::attachment::Options,
        assets: &crate::app::helpers::routing_helper::AssetConfig,
        routes: &crate::config::routes::Routes,
    ) -> Result<Self, MapError> {
        let attachment = row.image_attachment();
        let url = |style: Option<&str>| -> Result<String, MapError> {
            let source = attachment
                .url(
                    options,
                    style,
                    crate::support::paperclip::attachment::UrlOverrides::NONE,
                )
                .map_err(MapError::Attachment)?;
            crate::app::helpers::routing_helper::full_asset_url(&source, assets, routes)
                .map_err(MapError::Asset)
        };
        Ok(Self {
            shortcode: row.shortcode.clone(),
            original_url: url(None)?,
            static_url: url(Some("static"))?,
        })
    }

    pub fn from_records(
        rows: &[crate::models::custom_emoji::CustomEmojiRow],
        renderer: &crate::app::lib::inline_renderer::Renderer,
    ) -> crate::error::AppResult<Vec<Self>> {
        rows.iter()
            .map(|row| {
                Self::from_record(
                    row,
                    &renderer.paperclip,
                    &renderer.ctx.assets,
                    &renderer.ctx.routes,
                )
                .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub animate: bool,
    pub style: Option<String>,
    pub raw_shortcode: bool,
}

impl Options {
    fn is_animated(&self) -> bool {
        self.animate || self.style.is_some()
    }
}

fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

fn tag_for_emoji(shortcode: &str, emoji: &CustomEmoji, options: &Options) -> String {
    if options.raw_shortcode {
        return format!("<span translate=\"no\">:{}:</span>", escape_text(shortcode));
    }

    let animated = options.is_animated();
    let src = if animated {
        &emoji.original_url
    } else {
        &emoji.static_url
    };
    let class = if animated {
        "emojione"
    } else {
        "emojione custom-emoji"
    };

    let mut out = String::from("<img rel=\"emoji\" draggable=\"false\" width=\"16\" height=\"16\"");
    out.push_str(&format!(" class=\"{class}\""));
    if let Some(style) = &options.style {
        out.push_str(&format!(" style=\"{}\"", escape_once_html(style)));
    }
    out.push_str(&format!(
        " alt=\":{0}:\" title=\":{0}:\"",
        escape_once_html(shortcode)
    ));
    if !animated {
        out.push_str(&format!(
            " data-original=\"{}\" data-static=\"{}\"",
            escape_once_html(&emoji.original_url),
            escape_once_html(&emoji.static_url)
        ));
    }
    out.push_str(&format!(" src=\"{}\">", escape_once_html(src)));
    out
}

fn substitute(
    text: &str,
    emoji_map: &HashMap<&str, &CustomEmoji>,
    options: &Options,
) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut last_index = 0usize;
    let mut inside_shortname = false;
    let mut shortname_start = 0usize;
    let mut matched = false;

    for i in 0..chars.len() {
        if inside_shortname && chars[i] == ':' {
            inside_shortname = false;
            let shortcode: String = chars[shortname_start + 1..i].iter().collect();
            let char_after = chars.get(i + 1).copied();

            if char_after.is_some_and(is_disallowed_bounding) {
                continue;
            }
            let Some(emoji) = emoji_map.get(shortcode.as_str()) else {
                continue;
            };

            let gap: String = chars[last_index..shortname_start].iter().collect();
            out.push_str(&escape_text(&gap));
            out.push_str(&tag_for_emoji(&shortcode, emoji, options));
            last_index = i + 1;
            matched = true;
        } else if chars[i] == ':' && (i == 0 || !is_disallowed_bounding(chars[i - 1])) {
            inside_shortname = true;
            shortname_start = i;
        }
    }

    if !matched {
        return None;
    }
    let tail: String = chars[last_index..].iter().collect();
    out.push_str(&escape_text(&tail));
    Some(out)
}

fn rewrite(
    node: &Dom,
    invisible: bool,
    emoji_map: &HashMap<&str, &CustomEmoji>,
    options: &Options,
) -> Dom {
    match node {
        Dom::Text(text) => {
            if invisible {
                return node.clone();
            }
            match substitute(text, emoji_map, options) {
                Some(html) => Dom::Raw(html),
                None => node.clone(),
            }
        }
        Dom::Element {
            name,
            attributes,
            children,
        } => {
            let is_invisible = invisible
                || attributes.iter().any(|(attribute, value)| {
                    attribute == "class" && value.split_whitespace().any(|c| c == "invisible")
                });
            Dom::Element {
                name: name.clone(),
                attributes: attributes.clone(),
                children: children
                    .iter()
                    .map(|child| rewrite(child, is_invisible, emoji_map, options))
                    .collect(),
            }
        }
        other => other.clone(),
    }
}

pub fn format(html: &SafeHtml, custom_emojis: &[CustomEmoji], options: &Options) -> SafeHtml {
    if custom_emojis.is_empty() || is_blank(html.as_str()) {
        return html.clone();
    }

    let emoji_map: HashMap<&str, &CustomEmoji> = custom_emojis
        .iter()
        .map(|emoji| (emoji.shortcode.as_str(), emoji))
        .collect();

    let Ok(fragment) = crate::vendor::html_parse::parse_fragment_checked(html.as_str()) else {
        return SafeHtml::from(String::new());
    };
    let rewritten: Vec<Dom> = Dom::from_html(&fragment)
        .iter()
        .map(|node| rewrite(node, false, &emoji_map, options))
        .collect();

    SafeHtml::from(serialize(&rewritten))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emojis() -> Vec<CustomEmoji> {
        ["blobcat", "thinking"]
            .iter()
            .map(|s| CustomEmoji {
                shortcode: (*s).to_string(),
                original_url: format!("https://cdn.example/emoji/{s}.png"),
                static_url: format!("https://cdn.example/emoji/{s}_static.png"),
            })
            .collect()
    }

    fn run(html: &str) -> String {
        format(
            &SafeHtml::from(html.to_owned()),
            &emojis(),
            &Options::default(),
        )
        .into_string()
    }

    #[test]
    fn substitutes_a_shortcode() {
        let out = run("hello :blobcat: world");
        assert!(out.contains("<img rel=\"emoji\""), "{out}");
        assert!(out.contains("alt=\":blobcat:\""), "{out}");
        assert!(out.starts_with("hello <img"), "{out}");
        assert!(out.ends_with("> world"), "{out}");
    }

    #[test]
    fn leaves_unknown_shortcodes_alone() {
        assert_eq!(run(":unknown:"), ":unknown:");
        assert_eq!(run("no emoji here"), "no emoji here");
    }

    #[test]
    fn an_empty_emoji_list_short_circuits() {
        assert_eq!(
            format(
                &SafeHtml::from(":blobcat:".to_owned()),
                &[],
                &Options::default()
            )
            .as_str(),
            ":blobcat:"
        );
    }

    #[test]
    fn boundaries_reject_alphanumerics_and_colons() {
        assert_eq!(run(":blobcat:x"), ":blobcat:x");
        assert_eq!(run(":blobcat:1"), ":blobcat:1");
        assert_eq!(run(":blobcat:\u{e9}"), ":blobcat:\u{e9}");
        assert!(run(":blobcat:.").contains("<img"));
        assert!(run("(:blobcat:)").contains("<img"));
    }

    #[test]
    fn animate_switches_to_the_original_and_drops_the_data_attributes() {
        let out = format(
            &SafeHtml::from(":blobcat:".to_owned()),
            &emojis(),
            &Options {
                animate: true,
                ..Default::default()
            },
        );
        assert!(out.contains("class=\"emojione\""), "{out}");
        assert!(
            out.contains("src=\"https://cdn.example/emoji/blobcat.png\""),
            "{out}"
        );
        assert!(!out.contains("data-original"), "{out}");
    }

    #[test]
    fn a_style_implies_animation() {
        let options = Options {
            style: Some("width: 2em".into()),
            ..Default::default()
        };
        let out = format(&SafeHtml::from(":blobcat:".to_owned()), &emojis(), &options);
        assert!(out.contains("class=\"emojione\""), "{out}");
        assert!(out.contains("style=\"width: 2em\""), "{out}");
        assert!(!out.contains("data-original"), "{out}");
    }

    #[test]
    fn raw_shortcode_emits_a_span() {
        let options = Options {
            raw_shortcode: true,
            ..Default::default()
        };
        assert_eq!(
            format(&SafeHtml::from(":blobcat:".to_owned()), &emojis(), &options).as_str(),
            "<span translate=\"no\">:blobcat:</span>"
        );
    }

    #[test]
    fn parser_limits_return_safe_empty_html() {
        let deep = format!("{}:blobcat:{}", "<div>".repeat(401), "</div>".repeat(401));
        let output = format(&SafeHtml::from(deep), &emojis(), &Options::default());
        assert_eq!(output.as_str(), "");

        let attributes = (0..401)
            .map(|index| format!(" data-a{index}=\"x\""))
            .collect::<String>();
        let output = format(
            &SafeHtml::from(format!("<div{attributes}>:blobcat:</div>")),
            &emojis(),
            &Options::default(),
        );
        assert_eq!(output.as_str(), "");
    }

    #[test]
    fn shortcodes_inside_invisible_spans_are_left_alone() {
        let out = run("<span class=\"invisible\">:blobcat:</span>");
        assert_eq!(out, "<span class=\"invisible\">:blobcat:</span>", "{out}");

        let out = run("<div class=\"invisible\"><p><span>:blobcat:</span></p></div>");
        assert!(!out.contains("<img"), "{out}");

        let out = run("<p><span class=\"invisible\">:blobcat:</span> and :blobcat:</p>");
        assert_eq!(out.matches("<img").count(), 1, "{out}");
    }

    #[test]
    fn markup_is_preserved_and_text_is_escaped() {
        assert_eq!(run("<p>a &amp; b</p>"), "<p>a &amp; b</p>");
        assert!(
            run("<b>:blobcat:</b>").starts_with("<b><img"),
            "{}",
            run("<b>:blobcat:</b>")
        );
    }

    #[test]
    fn raw_text_element_contents_are_substituted_as_upstream_does() {
        assert!(
            run("<style>:blobcat:</style>").contains("<img"),
            "matches upstream"
        );
    }
}
