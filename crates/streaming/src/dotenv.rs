use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::env::Env;

const JS_WS: &str = r"[\t\n\x0b\x0c\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]";

const JS_WS_CHARS: [char; 25] = [
    '\t', '\n', '\u{0b}', '\u{0c}', '\r', ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}',
    '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}',
    '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}', '\u{feff}',
];

fn js_trim(value: &str) -> &str {
    value.trim_matches(|c| JS_WS_CHARS.contains(&c))
}

fn line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let pattern = concat!(
            r"(?m)^{ws}*(?:export{ws}+)?",
            r"([0-9A-Za-z_.\-]+)",
            r"(?:{ws}*={ws}*?|:{ws}+?)",
            r"({ws}*'(?:\\'|[^'])*'",
            r#"|{ws}*"(?:\\"|[^"])*""#,
            r"|{ws}*`(?:\\`|[^`])*`",
            r"|[^#\r\n]+)?",
            r"{ws}*(?:#.*)?$"
        )
        .replace("{ws}", JS_WS);

        Regex::new(&pattern).expect("dotenv LINE regex is valid")
    })
}

fn strip_surrounding_quotes(value: &str) -> &str {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return value;
    };

    if !matches!(first, '\'' | '"' | '`') {
        return value;
    }

    if value.chars().count() < 2 {
        return value;
    }

    if value.ends_with(first) {
        &value[first.len_utf8()..value.len() - first.len_utf8()]
    } else {
        value
    }
}

pub fn parse(src: &str) -> Vec<(String, String)> {
    let lines = src.replace("\r\n", "\n").replace('\r', "\n");

    let mut parsed = Vec::new();

    for capture in line_regex().captures_iter(&lines) {
        let key = capture.get(1).map(|m| m.as_str()).unwrap_or_default();

        let value = js_trim(capture.get(2).map(|m| m.as_str()).unwrap_or(""));

        let maybe_quote = value.chars().next();

        let value = strip_surrounding_quotes(value);

        let value = if maybe_quote == Some('"') {
            value.replace("\\n", "\n").replace("\\r", "\r")
        } else {
            value.to_string()
        };

        parsed.push((key.to_string(), value));
    }

    parsed
}

/// Upstream reads `.env` outside production; Fastodon runs only as production.
pub const DOTENV_FILE_NAME: &str = ".env.production";

pub fn streaming_dir(env: &Env, current_dir: &Path) -> PathBuf {
    if let Some(path) = env.get("STREAMING_DIR").filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }

    if current_dir.file_name().and_then(|name| name.to_str()) == Some("streaming") {
        current_dir.to_path_buf()
    } else {
        current_dir.join("streaming")
    }
}

pub fn dotenv_path(streaming_dir: &Path) -> PathBuf {
    streaming_dir
        .parent()
        .unwrap_or(streaming_dir)
        .join(DOTENV_FILE_NAME)
}

pub fn load(env: &mut Env, path: &Path) -> bool {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return false;
    };

    let mut collapsed: Vec<(String, String)> = Vec::new();
    for (key, value) in parse(&contents) {
        match collapsed.iter_mut().find(|(existing, _)| *existing == key) {
            Some((_, slot)) => *slot = value,
            None => collapsed.push((key, value)),
        }
    }

    for (key, value) in collapsed {
        env.set_if_absent(key, value);
    }

    true
}

#[cfg(test)]
mod load_tests {
    use super::*;

    static NEXT_DIR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn load_from(contents: &str, preset: &[(&str, &str)]) -> Env {
        let unique = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dotenv-load-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(".env");
        std::fs::write(&path, contents).expect("write .env");

        let mut env: Env = preset.iter().copied().collect();
        assert!(load(&mut env, &path));
        std::fs::remove_dir_all(&dir).ok();
        env
    }

    #[test]
    fn a_repeated_key_takes_its_last_value() {
        let env = load_from("DB_HOST=first\nDB_HOST=second\n", &[]);
        assert_eq!(env.get("DB_HOST"), Some("second"));

        let env = load_from("A=1\nB=2\nA=3\nA=4\n", &[]);
        assert_eq!(env.get("A"), Some("4"));
        assert_eq!(env.get("B"), Some("2"));
    }

    #[test]
    fn the_environment_beats_the_file() {
        let env = load_from("A=from_file\n", &[("A", "from_env")]);
        assert_eq!(env.get("A"), Some("from_env"));

        let env = load_from("A=one\nA=two\n", &[("A", "from_env")]);
        assert_eq!(env.get("A"), Some("from_env"));
    }

    #[test]
    fn a_missing_file_is_not_an_error() {
        let mut env = Env::default();
        assert!(!load(&mut env, Path::new("/nonexistent/.env")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(src: &str) -> Vec<(String, String)> {
        parse(src)
    }

    #[test]
    fn parses_basic_assignments() {
        assert_eq!(
            parsed("FOO=bar\nBAZ=qux"),
            vec![
                ("FOO".to_string(), "bar".to_string()),
                ("BAZ".to_string(), "qux".to_string()),
            ]
        );
    }

    #[test]
    fn trims_unquoted_values() {
        assert_eq!(parsed("FOO=  bar  "), vec![("FOO".into(), "bar".into())]);
    }

    #[test]
    fn supports_the_export_prefix() {
        assert_eq!(parsed("export FOO=bar"), vec![("FOO".into(), "bar".into())]);
    }

    #[test]
    fn supports_colon_syntax() {
        assert_eq!(parsed("FOO: bar"), vec![("FOO".into(), "bar".into())]);
    }

    #[test]
    fn strips_matching_quotes() {
        assert_eq!(parsed(r#"FOO="bar""#), vec![("FOO".into(), "bar".into())]);
        assert_eq!(parsed("FOO='bar'"), vec![("FOO".into(), "bar".into())]);
        assert_eq!(parsed("FOO=`bar`"), vec![("FOO".into(), "bar".into())]);
    }

    #[test]
    fn expands_escapes_only_in_double_quotes() {
        assert_eq!(
            parsed(r#"FOO="line1\nline2""#),
            vec![("FOO".into(), "line1\nline2".into())]
        );
        assert_eq!(
            parsed(r"FOO='line1\nline2'"),
            vec![("FOO".into(), r"line1\nline2".into())]
        );
        assert_eq!(
            parsed(r"FOO=`line1\nline2`"),
            vec![("FOO".into(), r"line1\nline2".into())]
        );
    }

    #[test]
    fn quoted_values_keep_their_whitespace_and_hashes() {
        assert_eq!(
            parsed(r#"FOO="  spaced  ""#),
            vec![("FOO".into(), "  spaced  ".into())]
        );
        assert_eq!(
            parsed(r#"FOO="bar#notacomment""#),
            vec![("FOO".into(), "bar#notacomment".into())]
        );
    }

    #[test]
    fn hash_terminates_an_unquoted_value_without_needing_a_space() {
        assert_eq!(parsed("FOO=bar#baz"), vec![("FOO".into(), "bar".into())]);
        assert_eq!(
            parsed("FOO=bar # trailing"),
            vec![("FOO".into(), "bar".into())]
        );
    }

    #[test]
    fn skips_comment_lines_and_blanks() {
        assert_eq!(
            parsed("# a comment\n\nFOO=bar\n\n# another\nBAZ=qux\n"),
            vec![
                ("FOO".to_string(), "bar".to_string()),
                ("BAZ".to_string(), "qux".to_string()),
            ]
        );
    }

    #[test]
    fn empty_values_become_empty_strings() {
        assert_eq!(parsed("FOO="), vec![("FOO".into(), String::new())]);
        assert_eq!(parsed(r#"FOO="""#), vec![("FOO".into(), String::new())]);
    }

    #[test]
    fn multiline_double_quoted_values() {
        assert_eq!(
            parsed("FOO=\"line1\nline2\""),
            vec![("FOO".into(), "line1\nline2".into())]
        );
    }

    #[test]
    fn normalizes_crlf() {
        assert_eq!(
            parsed("FOO=bar\r\nBAZ=qux\r\n"),
            vec![
                ("FOO".to_string(), "bar".to_string()),
                ("BAZ".to_string(), "qux".to_string()),
            ]
        );
    }

    #[test]
    fn keys_may_contain_dots_and_dashes() {
        assert_eq!(
            parsed("FOO.BAR=1\nFOO-BAZ=2"),
            vec![
                ("FOO.BAR".to_string(), "1".to_string()),
                ("FOO-BAZ".to_string(), "2".to_string()),
            ]
        );
    }

    #[test]
    fn mismatched_quotes_are_left_alone() {
        assert_eq!(strip_surrounding_quotes(r#"'abc""#), r#"'abc""#);
        assert_eq!(strip_surrounding_quotes("'"), "'");
        assert_eq!(strip_surrounding_quotes("''"), "");
    }

    #[test]
    fn resolves_the_runtime_directory_and_dotenv_path() {
        let env: Env = [("STREAMING_DIR", "/home/mastodon/live/streaming")]
            .into_iter()
            .collect();
        assert_eq!(
            streaming_dir(&env, Path::new("/unrelated")),
            Path::new("/home/mastodon/live/streaming")
        );
        assert_eq!(
            streaming_dir(&Env::default(), Path::new("/opt/mastodon")),
            Path::new("/opt/mastodon/streaming")
        );
        assert_eq!(
            streaming_dir(&Env::default(), Path::new("/src/crates/streaming")),
            Path::new("/src/crates/streaming")
        );

        let path = dotenv_path(Path::new("/srv/mastodon/streaming"));
        assert_eq!(path, Path::new("/srv/mastodon/.env.production"));
    }

    #[test]
    fn the_existing_environment_wins() {
        let mut env: Env = [("ALREADY", "from-process")].into_iter().collect();

        for (key, value) in parse("ALREADY=from-file\nFRESH=from-file") {
            env.set_if_absent(key, value);
        }

        assert_eq!(env.get("ALREADY"), Some("from-process"));
        assert_eq!(env.get("FRESH"), Some("from-file"));
    }

    #[test]
    fn an_empty_process_value_still_counts_as_set() {
        let mut env: Env = [("EMPTY", "")].into_iter().collect();
        for (key, value) in parse("EMPTY=from-file") {
            env.set_if_absent(key, value);
        }
        assert_eq!(env.get("EMPTY"), Some(""));
    }
}
