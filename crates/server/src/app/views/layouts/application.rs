use indexmap::IndexMap;

use crate::vendor::action_view::escape_once_html;

pub const MASK_ICON_COLOR: &str = "#6364FF";

pub const MASK_ICON: &str = "images/logo-symbol-icon.svg";

pub struct Layout<'a> {
    pub html_attributes: &'a IndexMap<&'static str, String>,
    pub cdn_host: Option<&'a str>,
    pub storage_host: Option<&'a str>,
    pub favicons: &'a [(u32, String)],
    pub apple_icons: &'a [(u32, String)],
    pub mask_icon: Option<&'a str>,
    pub manifest_path: &'a str,
    pub javascript_inline_tag: &'a str,
    pub theme_color_tags: &'a str,
    pub html_title: &'a str,
    pub theme_style_tags: &'a str,
    pub vite_polyfills_tag: Option<&'a str>,
    pub vite_inert_stylesheet: &'a str,
    pub vite_common_tag: &'a str,
    pub vite_preload_locale: &'a str,
    pub csrf_meta_tags: Option<&'a str>,
    pub csp_nonce: &'a str,
    pub custom_stylesheet: Option<&'a str>,
    pub header_tags: Option<&'a str>,
    pub body_classes: &'a str,
    pub content: &'a str,
}

fn void(name: &str, attributes: &[(&str, Attribute<'_>)]) -> String {
    format!("<{name}{}>", render_attributes(attributes))
}

enum Attribute<'a> {
    Text(&'a str),
    Owned(String),
}

fn render_attributes(attributes: &[(&str, Attribute<'_>)]) -> String {
    let mut sorted: Vec<&(&str, Attribute<'_>)> = attributes.iter().collect();
    sorted.sort_by_key(|(name, _)| *name);
    sorted
        .iter()
        .map(|(name, value)| match value {
            Attribute::Text(value) => format!(" {name}=\"{}\"", escape_once_html(value)),
            Attribute::Owned(value) => format!(" {name}=\"{}\"", escape_once_html(value)),
        })
        .collect()
}

fn line(out: &mut String, value: &str) {
    out.push_str(value);
    out.push('\n');
}

pub fn render(layout: &Layout<'_>) -> String {
    let mut out = String::new();
    line(&mut out, "<!DOCTYPE html>");

    let html: Vec<(&str, Attribute<'_>)> = layout
        .html_attributes
        .iter()
        .map(|(name, value)| (*name, Attribute::Text(value.as_str())))
        .collect();
    line(&mut out, &void("html", &html));
    line(&mut out, "<head>");
    line(
        &mut out,
        &void("meta", &[("charset", Attribute::Text("utf-8"))]),
    );
    line(
        &mut out,
        &void(
            "meta",
            &[
                (
                    "content",
                    Attribute::Text("width=device-width, initial-scale=1, viewport-fit=cover"),
                ),
                ("name", Attribute::Text("viewport")),
            ],
        ),
    );

    if let Some(cdn_host) = layout.cdn_host {
        line(
            &mut out,
            &void(
                "link",
                &[
                    ("href", Attribute::Text(cdn_host)),
                    ("rel", Attribute::Text("dns-prefetch")),
                ],
            ),
        );
        line(
            &mut out,
            &void(
                "meta",
                &[
                    ("content", Attribute::Text(cdn_host)),
                    ("name", Attribute::Text("cdn-host")),
                ],
            ),
        );
    }

    if let Some(storage_host) = layout.storage_host {
        line(
            &mut out,
            &void(
                "link",
                &[
                    ("href", Attribute::Text(storage_host)),
                    ("rel", Attribute::Text("dns-prefetch")),
                ],
            ),
        );
    }

    for (size, href) in layout.favicons {
        line(
            &mut out,
            &void(
                "link",
                &[
                    ("href", Attribute::Text(href)),
                    ("rel", Attribute::Text("icon")),
                    ("sizes", Attribute::Owned(format!("{size}x{size}"))),
                    ("type", Attribute::Text("image/png")),
                ],
            ),
        );
    }

    for (size, href) in layout.apple_icons {
        line(
            &mut out,
            &void(
                "link",
                &[
                    ("href", Attribute::Text(href)),
                    ("rel", Attribute::Text("apple-touch-icon")),
                    ("sizes", Attribute::Owned(format!("{size}x{size}"))),
                ],
            ),
        );
    }

    if let Some(mask_icon) = layout.mask_icon {
        line(
            &mut out,
            &void(
                "link",
                &[
                    ("color", Attribute::Text(MASK_ICON_COLOR)),
                    ("href", Attribute::Text(mask_icon)),
                    ("rel", Attribute::Text("mask-icon")),
                ],
            ),
        );
    }

    line(
        &mut out,
        &void(
            "link",
            &[
                ("href", Attribute::Text(layout.manifest_path)),
                ("rel", Attribute::Text("manifest")),
            ],
        ),
    );
    line(&mut out, layout.javascript_inline_tag);
    line(&mut out, layout.theme_color_tags);
    line(
        &mut out,
        &void(
            "meta",
            &[
                ("content", Attribute::Text("yes")),
                ("name", Attribute::Text("mobile-web-app-capable")),
            ],
        ),
    );
    line(
        &mut out,
        &format!("<title>{}</title>", escape_once_html(layout.html_title)),
    );
    line(&mut out, layout.theme_style_tags);
    // `vite_client_tag` and `vite_react_refresh_tag`, which render nothing without the Vite dev
    // server, leave their lines empty.
    line(&mut out, "");
    line(&mut out, "");
    line(&mut out, layout.vite_polyfills_tag.unwrap_or(""));
    line(&mut out, layout.vite_inert_stylesheet);
    line(&mut out, layout.vite_common_tag);
    line(&mut out, layout.vite_preload_locale);
    line(&mut out, layout.csrf_meta_tags.unwrap_or(""));
    line(
        &mut out,
        &void(
            "meta",
            &[
                ("content", Attribute::Text(layout.csp_nonce)),
                ("name", Attribute::Text("style-nonce")),
                ("nonce", Attribute::Text(layout.csp_nonce)),
                ("property", Attribute::Text("csp-nonce")),
            ],
        ),
    );
    line(&mut out, layout.custom_stylesheet.unwrap_or(""));
    line(&mut out, layout.header_tags.unwrap_or(""));
    line(&mut out, "</head>");
    line(
        &mut out,
        &void("body", &[("class", Attribute::Text(layout.body_classes))]),
    );
    line(&mut out, layout.content);
    line(&mut out, "</body>");
    line(&mut out, "</html>");
    out
}
