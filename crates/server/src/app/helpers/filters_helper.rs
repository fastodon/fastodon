use crate::vendor::action_view::escape_once_html;

pub const KEYWORDS_LIMIT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Translation<'a> {
    pub text: &'a str,
    pub html_safe: bool,
}

fn render_translation(value: Translation<'_>) -> String {
    if value.html_safe {
        value.text.to_owned()
    } else {
        escape_once_html(value.text)
    }
}

pub fn filter_action_label(label: Translation<'_>, hint: Translation<'_>) -> String {
    format!(
        "{}<span class=\"hint\">{}</span>",
        render_translation(label),
        render_translation(hint)
    )
}

pub fn filter_keywords(keywords: &[&str]) -> String {
    let mut shown: Vec<&str> = keywords.iter().take(KEYWORDS_LIMIT).copied().collect();
    if keywords.len() > KEYWORDS_LIMIT {
        shown.push("…");
    }
    shown.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_with_comma_space() {
        assert_eq!(filter_keywords(&["spoiler", "cw"]), "spoiler, cw");
        assert_eq!(filter_keywords(&[]), "");
        assert_eq!(filter_keywords(&["only"]), "only");
    }

    #[test]
    fn appends_ellipsis_beyond_the_limit() {
        let five = ["a", "b", "c", "d", "e"];
        assert_eq!(filter_keywords(&five), "a, b, c, d, e");
        let six = ["a", "b", "c", "d", "e", "f"];
        assert_eq!(filter_keywords(&six), "a, b, c, d, e, …");
    }

    #[test]
    fn action_label_preserves_safe_fragments_and_escapes_plain_text() {
        assert_eq!(
            filter_action_label(
                Translation {
                    text: "<b>unsafe</b>",
                    html_safe: false,
                },
                Translation {
                    text: "<em>safe</em>",
                    html_safe: true,
                },
            ),
            "&lt;b&gt;unsafe&lt;/b&gt;<span class=\"hint\"><em>safe</em></span>"
        );
    }
}
