use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub const BODY_CLASSES: &str = "error";

pub const ILLUSTRATION: &str = "/oops.png";

pub struct Layout<'a> {
    pub locale: &'a str,
    pub page_title: &'a str,
    pub site_title: &'a str,
    pub vite_polyfills_tag: Option<&'a str>,
    pub vite_theme_selection_tag: &'a str,
    pub theme_style_tags: &'a str,
    pub vite_error_tag: &'a str,
    pub content: &'a str,
}

pub fn html_title(page_title: &str, site_title: &str) -> String {
    format!("{page_title} - {}", escape_once_html(site_title))
}

pub fn render(layout: &Layout<'_>) -> String {
    let mut out = String::new();
    let line = |out: &mut String, value: &str| {
        out.push_str(value);
        out.push('\n');
    };

    line(&mut out, "<!DOCTYPE html>");
    line(
        &mut out,
        &format!(
            "<html data-color-scheme=\"auto\" data-contrast=\"auto\" lang=\"{}\">",
            escape_once_html(layout.locale)
        ),
    );
    line(&mut out, "<head>");
    line(
        &mut out,
        "<meta content=\"text/html; charset=UTF-8\" http-equiv=\"Content-Type\">",
    );
    line(&mut out, "<meta charset=\"utf-8\">");
    line(
        &mut out,
        &format!(
            "<title>{}</title>",
            html_title(layout.page_title, layout.site_title)
        ),
    );
    line(
        &mut out,
        "<meta content=\"width=device-width,initial-scale=1\" name=\"viewport\">",
    );
    // `vite_client_tag` and `vite_react_refresh_tag`, which render nothing without the Vite dev
    // server, leave their lines empty.
    line(&mut out, "");
    line(&mut out, "");
    line(&mut out, layout.vite_polyfills_tag.unwrap_or(""));
    line(&mut out, layout.vite_theme_selection_tag);
    line(&mut out, layout.theme_style_tags);
    line(&mut out, layout.vite_error_tag);
    line(&mut out, "</head>");
    line(&mut out, "<body class=\"error\">");
    line(&mut out, "<main class=\"dialog\">");
    line(&mut out, "<div class=\"dialog__illustration\">");
    line(
        &mut out,
        &format!(
            "<img alt=\"{}\" src=\"{ILLUSTRATION}\">",
            escape_once_html(layout.site_title)
        ),
    );
    line(&mut out, "</div>");
    line(&mut out, "<div class=\"dialog__message\">");
    line(&mut out, &format!("<h1>{}</h1>", layout.content));
    line(
        &mut out,
        &format!(
            "<a class=\"button button-secondary\" href=\"/\">{}</a>",
            escape_once_html(t(layout.locale, "errors.go_home"))
        ),
    );
    line(&mut out, "</div>");
    line(&mut out, "</main>");
    line(&mut out, "</body>");
    line(&mut out, "</html>");
    out
}
