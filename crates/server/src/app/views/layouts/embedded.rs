use crate::vendor::action_view::escape_once_html;

pub const BODY_CLASSES: &str = "embed";

pub const COLOR_SCHEME: &str = "light";

pub struct Layout<'a> {
    pub locale: &'a str,
    pub cdn_host: Option<&'a str>,
    pub storage_host: Option<&'a str>,
    pub javascript_inline_tag: &'a str,
    pub vite_polyfills_tag: Option<&'a str>,
    pub theme_style_tags: &'a str,
    pub vite_preload_locale: &'a str,
    pub initial_state: &'a str,
    pub vite_embed_tag: &'a str,
    pub content: &'a str,
    /// `request.content_security_policy_nonce`, for the `style-nonce` meta tag.
    pub csp_nonce: &'a str,
}

fn line(out: &mut String, value: &str) {
    out.push_str(value);
    out.push('\n');
}

pub fn render(layout: &Layout<'_>) -> String {
    let mut out = String::new();
    line(&mut out, "<!DOCTYPE html>");
    line(
        &mut out,
        &format!(
            "<html data-color-scheme=\"{COLOR_SCHEME}\" data-contrast=\"auto\" lang=\"{}\">",
            escape_once_html(layout.locale)
        ),
    );
    line(&mut out, "<head>");
    line(&mut out, "<meta charset=\"utf-8\">");
    line(&mut out, "<meta content=\"noindex\" name=\"robots\">");

    if let Some(cdn_host) = layout.cdn_host {
        let cdn_host = escape_once_html(cdn_host);
        line(
            &mut out,
            &format!("<link href=\"{cdn_host}\" rel=\"dns-prefetch\">"),
        );
        line(
            &mut out,
            &format!("<meta content=\"{cdn_host}\" name=\"cdn-host\">"),
        );
    }

    if let Some(storage_host) = layout.storage_host {
        line(
            &mut out,
            &format!(
                "<link href=\"{}\" rel=\"dns-prefetch\">",
                escape_once_html(storage_host)
            ),
        );
    }

    line(&mut out, layout.javascript_inline_tag);
    // `vite_client_tag` and `vite_react_refresh_tag`, which render nothing without the Vite dev
    // server, leave their lines empty.
    line(&mut out, "");
    line(&mut out, "");
    line(&mut out, layout.vite_polyfills_tag.unwrap_or(""));
    line(&mut out, layout.theme_style_tags);
    line(&mut out, layout.vite_preload_locale);
    line(&mut out, layout.initial_state);
    line(&mut out, layout.vite_embed_tag);
    let nonce = escape_once_html(layout.csp_nonce);
    line(
        &mut out,
        &format!(
            "<meta content=\"{nonce}\" name=\"style-nonce\" nonce=\"{nonce}\" property=\"csp-nonce\">"
        ),
    );
    line(&mut out, "</head>");
    line(&mut out, "<body class=\"embed\">");
    line(&mut out, layout.content);
    line(&mut out, "</body>");
    line(&mut out, "</html>");
    out
}
