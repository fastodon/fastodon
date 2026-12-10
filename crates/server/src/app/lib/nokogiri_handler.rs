pub use crate::vendor::case_folding::case_fold;

pub fn casecmp(left: &str, right: &str) -> bool {
    case_fold(left) == case_fold(right)
}

fn is_html5_space(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\u{c}' | '\r')
}

pub fn link_rel_include(token_list: &str, token: &str) -> bool {
    let needle = crate::vendor::ruby_string::downcase(token);

    crate::vendor::ruby_string::downcase(token_list)
        .split(is_html5_space)
        .any(|candidate| candidate == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casecmp_folds_but_link_rel_include_only_downcases() {
        assert!(casecmp("ß", "ss"));
        assert!(!link_rel_include("ß", "ss"));

        assert!(casecmp("ﬁ", "fi"));
        assert!(!link_rel_include("ﬁ", "fi"));

        assert!(casecmp("deſcription", "description"));
        assert!(!link_rel_include("ſtylesheet", "stylesheet"));
    }

    #[test]
    fn folding_has_limits() {
        assert!(!casecmp("İ", "i"));
        assert!(!casecmp("ı", "I"));
        assert!(!casecmp("\u{e9}", "e\u{301}"));
        assert!(casecmp("Σ", "σ"));
        assert!(casecmp("Σ", "ς"));
    }

    #[test]
    fn vertical_tab_does_not_separate_tokens_but_form_feed_does() {
        assert!(link_rel_include("me\u{c}nofollow", "me"));
        assert!(!link_rel_include("me\u{b}nofollow", "me"));
        assert!(link_rel_include("a\tme\nb", "me"));
        assert!(link_rel_include("me\r\nnofollow", "me"));
        assert!(!link_rel_include("me,nofollow", "me"));
        assert!(!link_rel_include("me\u{a0}nofollow", "me"));
    }

    #[test]
    fn matching_is_case_insensitive_on_both_sides() {
        assert!(link_rel_include("ME", "me"));
        assert!(link_rel_include("me", "ME"));
        assert!(link_rel_include("pretty IcoN", "icon"));
        assert!(casecmp("OG:TITLE", "og:title"));
        assert!(casecmp("descripTION", "description"));
    }

    #[test]
    fn an_absent_attribute_matches_nothing() {
        assert!(!link_rel_include("", "me"));
        assert!(!casecmp("", "og:title"));
        assert!(casecmp("", ""));
    }

    #[test]
    fn a_substring_is_not_a_token() {
        assert!(!link_rel_include("menofollow", "me"));
        assert!(!link_rel_include("nofollow", "me"));
    }
}
