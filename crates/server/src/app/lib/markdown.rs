use crate::vendor::redcarpet::{self, Flags};

pub fn render(text: &str) -> String {
    String::from_utf8_lossy(&redcarpet::render(text.as_bytes(), Flags::default())).into_owned()
}

pub fn render_without_images(text: &str) -> String {
    let flags = Flags {
        no_images: true,
        ..Flags::default()
    };
    String::from_utf8_lossy(&redcarpet::render(text.as_bytes(), flags)).into_owned()
}

pub fn strict_flags() -> Flags {
    Flags {
        escape_html: true,
        no_images: true,
        ..Flags::default()
    }
}

pub fn render_strict(text: &str) -> String {
    String::from_utf8_lossy(&redcarpet::render(text.as_bytes(), strict_flags())).into_owned()
}

/// `text.gsub('%{domain}', local_domain)`: Mastodon 5 substitutes the one placeholder literally,
/// so other `%` sequences are left as they are.
pub fn interpolate_domain(text: &str, domain: &str) -> String {
    text.replace("%{domain}", domain)
}

pub fn render_strict_with_domain(text: &str, domain: &str) -> String {
    render_strict(&interpolate_domain(text, domain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_reference_is_substituted() {
        assert_eq!(
            interpolate_domain("hosted at %{domain} today", "social.example"),
            "hosted at social.example today"
        );
    }

    #[test]
    fn a_doubled_percent_is_left_alone() {
        assert_eq!(interpolate_domain("100%% sure", "x"), "100%% sure");
    }

    #[test]
    fn every_reference_is_substituted() {
        assert_eq!(
            interpolate_domain("%{domain} and %{domain}", "x"),
            "x and x"
        );
    }

    #[test]
    fn an_unknown_reference_is_left_alone() {
        assert_eq!(interpolate_domain("%{other} kept", "x"), "%{other} kept");
    }

    #[test]
    fn a_bare_percent_is_kept() {
        assert_eq!(interpolate_domain("50% off", "x"), "50% off");
        assert_eq!(interpolate_domain("trailing %", "x"), "trailing %");
        assert_eq!(interpolate_domain("%{unclosed", "x"), "%{unclosed");
    }

    #[test]
    fn the_plain_renderer_keeps_html_and_images() {
        assert_eq!(render("# hi\n"), "<h1>hi</h1>\n");
        assert_eq!(render(""), "");
        assert_eq!(render("<b>x</b>\n"), "<p><b>x</b></p>\n");
    }

    #[test]
    fn the_strict_renderer_escapes_html_and_drops_images() {
        assert_eq!(render_strict("<b>x</b>\n"), "<p>&lt;b&gt;x&lt;/b&gt;</p>\n");
        assert_eq!(render_strict("![alt](/a.png)\n"), "<p>![alt](/a.png)</p>\n");
    }

    #[test]
    fn the_image_free_renderer_keeps_html() {
        assert_eq!(render_without_images("<b>x</b>\n"), "<p><b>x</b></p>\n");
        assert_eq!(
            render_without_images("![alt](/a.png)\n"),
            "<p>![alt](/a.png)</p>\n"
        );
    }
}
