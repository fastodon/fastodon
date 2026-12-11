use crate::vendor::ruby_string::is_blank;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;

pub type Env = BTreeMap<String, String>;

pub fn process() -> &'static Env {
    static ENVIRONMENT: OnceLock<Env> = OnceLock::new();
    ENVIRONMENT.get_or_init(|| try_from_process().unwrap_or_else(|error| panic!("{error}")))
}

pub fn try_from_process() -> Result<Env, DotenvError> {
    let environment = std::env::vars().collect::<Env>();
    let root = super::paths::rails_root(&environment);
    let rails_env = RailsEnv::from_env(&environment);
    let mut environment = load_dotenv(environment, &root, rails_env)?;
    with_default_rails_env(&mut environment);
    Ok(environment)
}

/// Deviation: upstream refuses to start without RAILS_ENV. Fastodon runs as production unless it
/// says otherwise, so everything that reads RAILS_ENV sees `production` when it is not set.
pub fn with_default_rails_env(environment: &mut Env) {
    environment
        .entry("RAILS_ENV".to_owned())
        .or_insert_with(|| RailsEnv::Production.name().to_owned());
}

#[derive(Debug, thiserror::Error)]
pub enum DotenvError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Line {0:?} has an unset variable")]
    UnsetExport(String),
    #[error("cannot execute dotenv command: {0}")]
    Command(#[source] std::io::Error),
}

fn line_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r#"(?m)^[ \t\n\x0b\x0c]*(?P<export>export[ \t\n\x0b\x0c]+)?(?P<key>[A-Za-z0-9_.]+)(?:(?:[ \t\n\x0b\x0c]*=[ \t\n\x0b\x0c]*?|:[ \t\n\x0b\x0c]+?)(?P<value>[ \t\n\x0b\x0c]*'(?:\\'|[^'])*'|[ \t\n\x0b\x0c]*"(?:\\"|[^"])*"|[^#\n]+)?)?[ \t\n\x0b\x0c]*(?:#.*)?$"#,
        )
        .expect("dotenv line regex")
    })
}

fn unescape_characters(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 1 < bytes.len() && bytes[index + 1] != b'$' {
            result.push(bytes[index + 1]);
            index += 2;
        } else {
            result.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(result).expect("unescaping preserves UTF-8")
}

fn variable_end(bytes: &[u8], dollar: usize) -> (usize, Option<&str>) {
    let mut cursor = dollar + 1;
    if bytes.get(cursor) == Some(&b'{') {
        cursor += 1;
    }
    let name_start = cursor;
    while bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        cursor += 1;
    }
    let name_end = cursor;
    if bytes.get(cursor) == Some(&b'}') {
        cursor += 1;
    }
    let name = (name_end > name_start)
        .then(|| std::str::from_utf8(&bytes[name_start..name_end]).expect("ASCII variable"));
    (cursor, name)
}

fn substitute_variables(value: &str, parsed: &Env, environment: &Env) -> String {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes[index] == b'\\'
            && bytes.get(index + 1) == Some(&b'$')
            && bytes.get(index + 2) != Some(&b'(');
        let dollar = if escaped { index + 1 } else { index };
        if bytes.get(dollar) != Some(&b'$') || bytes.get(dollar + 1) == Some(&b'(') {
            result.push(bytes[index]);
            index += 1;
            continue;
        }
        let (end, name) = variable_end(bytes, dollar);
        if escaped {
            result.extend_from_slice(&bytes[dollar..end]);
        } else if let Some(name) = name {
            if let Some(value) = parsed.get(name).or_else(|| environment.get(name)) {
                result.extend_from_slice(value.as_bytes());
            }
        } else {
            result.extend_from_slice(&bytes[dollar..end]);
        }
        index = end;
    }
    String::from_utf8(result).expect("substitution preserves UTF-8")
}

fn command_end(bytes: &[u8], dollar: usize) -> Option<usize> {
    if bytes.get(dollar) != Some(&b'$') || bytes.get(dollar + 1) != Some(&b'(') {
        return None;
    }
    let mut openings = vec![dollar + 1];
    let mut cursor = dollar + 2;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'(' => openings.push(cursor),
            b')' => {
                if openings.last() == Some(&(cursor - 1)) {
                    return None;
                }
                openings.pop()?;
                if openings.is_empty() {
                    return Some(cursor);
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    None
}

fn chomp(mut value: String) -> String {
    if value.ends_with("\r\n") {
        value.truncate(value.len() - 2);
    } else if value.ends_with(['\n', '\r']) {
        value.pop();
    }
    value
}

fn substitute_commands(
    value: &str,
    parsed: &Env,
    environment: &Env,
) -> Result<String, DotenvError> {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes[index] == b'\\'
            && bytes.get(index + 1) == Some(&b'$')
            && bytes.get(index + 2) == Some(&b'(');
        let dollar = if escaped { index + 1 } else { index };
        let Some(end) = command_end(bytes, dollar) else {
            result.push(bytes[index]);
            index += 1;
            continue;
        };
        if escaped {
            result.extend_from_slice(&bytes[dollar..=end]);
        } else {
            let command = std::str::from_utf8(&bytes[dollar + 2..end])
                .expect("command slice preserves UTF-8");
            let command = substitute_variables(command, parsed, environment);
            let output = Command::new("/bin/sh")
                .arg("-c")
                .arg(command)
                .envs(environment)
                .stderr(std::process::Stdio::inherit())
                .output()
                .map_err(DotenvError::Command)?;
            result.extend_from_slice(
                chomp(String::from_utf8_lossy(&output.stdout).into_owned()).as_bytes(),
            );
        }
        index = end + 1;
    }
    Ok(String::from_utf8(result).expect("substitution preserves UTF-8"))
}

fn parse_value(value: &str, parsed: &Env, environment: &Env) -> Result<String, DotenvError> {
    let value = value.trim_matches(|character| {
        matches!(
            character,
            '\0' | ' ' | '\t' | '\n' | '\r' | '\u{000b}' | '\u{000c}'
        )
    });
    let quoted = value
        .as_bytes()
        .first()
        .copied()
        .filter(|quote| matches!(quote, b'\'' | b'"'))
        .filter(|quote| value.as_bytes().last() == Some(quote));
    let value = match quoted {
        Some(_) if value.len() >= 2 => &value[1..value.len() - 1],
        _ => value,
    };
    if quoted == Some(b'\'') {
        return Ok(value.to_owned());
    }
    let value = if quoted == Some(b'"') {
        let legacy = parsed
            .get("DOTENV_LINEBREAK_MODE")
            .or_else(|| environment.get("DOTENV_LINEBREAK_MODE"))
            .is_some_and(|mode| mode == "legacy");
        if legacy {
            value.replace("\\n", "\n").replace("\\r", "\r")
        } else {
            value.replace("\\n", "\\\\n").replace("\\r", "\\\\r")
        }
    } else {
        value.to_owned()
    };
    let value = unescape_characters(&value);
    let value = substitute_commands(&value, parsed, environment)?;
    Ok(substitute_variables(&value, parsed, environment))
}

pub fn parse_dotenv(source: &str, environment: &Env) -> Result<Env, DotenvError> {
    let source = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut parsed = Env::new();
    for captures in line_regex().captures_iter(&source) {
        let whole = captures.get(0).map_or("", |value| value.as_str());
        let key = captures.name("key").map_or("", |value| value.as_str());
        if key != "DOTENV_LINEBREAK_MODE" {
            if let Some(value) = environment.get(key) {
                parsed.insert(key.to_owned(), value.clone());
                continue;
            }
        }
        let value = captures.name("value");
        if captures.name("export").is_some() && value.is_none() {
            if !parsed.contains_key(key) {
                return Err(DotenvError::UnsetExport(whole.to_owned()));
            }
            continue;
        }
        parsed.insert(
            key.to_owned(),
            parse_value(
                value.map_or("", |value| value.as_str()),
                &parsed,
                environment,
            )?,
        );
    }
    Ok(parsed)
}

pub fn dotenv_files(rails_env: RailsEnv) -> Vec<String> {
    let name = rails_env.name();
    let mut files = vec![format!(".env.{name}.local")];
    if !rails_env.is_test() {
        files.push(".env.local".to_owned());
    }
    files.push(format!(".env.{name}"));
    files.push(".env".to_owned());
    files
}

pub fn load_dotenv(
    mut environment: Env,
    root: &Path,
    rails_env: RailsEnv,
) -> Result<Env, DotenvError> {
    for filename in dotenv_files(rails_env) {
        let path = root.join(filename);
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(source)
                if matches!(
                    source.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::IsADirectory
                ) =>
            {
                continue;
            }
            Err(source) => return Err(DotenvError::Io { path, source }),
        };
        let parsed = parse_dotenv(&contents, &environment)?;
        for (key, value) in parsed {
            environment.entry(key).or_insert(value);
        }
    }
    Ok(environment)
}

pub fn get<'a>(env: &'a Env, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str)
}

pub fn fetch<'a>(env: &'a Env, key: &str, default: &'a str) -> &'a str {
    get(env, key).unwrap_or(default)
}

pub fn is_true(env: &Env, key: &str) -> bool {
    get(env, key) == Some("true")
}

pub fn presence<'a>(env: &'a Env, key: &str) -> Option<&'a str> {
    get(env, key).filter(|value| !is_blank(value))
}

#[cfg(test)]
pub fn from_pairs(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// Deviation: Fastodon has no development environment. Upstream also accepts `development`
/// (and treats an unknown name as its own environment); the port runs only as production or test,
/// and as production when RAILS_ENV is not set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidRailsEnv {
    Unsupported(String),
}

impl std::fmt::Display for InvalidRailsEnv {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(name) => write!(
                formatter,
                "RAILS_ENV is {name:?}, but Fastodon runs only as \"production\" or \"test\".",
            ),
        }
    }
}

impl std::error::Error for InvalidRailsEnv {}

pub fn require_rails_env(env: &Env) -> Result<RailsEnv, InvalidRailsEnv> {
    match env.get("RAILS_ENV").map(String::as_str) {
        None | Some("production") => Ok(RailsEnv::Production),
        Some("test") => Ok(RailsEnv::Test),
        Some(other) => Err(InvalidRailsEnv::Unsupported(other.to_owned())),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailsEnv {
    Test,
    Production,
}

impl RailsEnv {
    /// The entrypoints refuse anything but `production` and `test` (`require_rails_env`), so
    /// code reading the environment again treats every other value as production.
    pub fn from_env(env: &Env) -> Self {
        match get(env, "RAILS_ENV") {
            Some("test") => Self::Test,
            _ => Self::Production,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Production => "production",
        }
    }

    pub fn is_production(self) -> bool {
        self == Self::Production
    }

    pub fn is_test(self) -> bool {
        self == Self::Test
    }

    /// `Rails.env.local?`, which with no development environment is the test environment.
    pub fn is_local(self) -> bool {
        self == Self::Test
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::from_pairs as env;

    #[test]
    fn absent_and_empty_differ() {
        let e = env(&[("EMPTY", "")]);
        assert_eq!(fetch(&e, "EMPTY", "default"), "");
        assert_eq!(fetch(&e, "ABSENT", "default"), "default");
        assert_eq!(presence(&e, "EMPTY"), None);
    }

    #[test]
    fn is_true_is_case_sensitive() {
        assert!(is_true(&env(&[("X", "true")]), "X"));
        assert!(!is_true(&env(&[("X", "TRUE")]), "X"));
        assert!(!is_true(&env(&[]), "X"));
    }

    #[test]
    fn only_production_and_test_are_environments() {
        assert_eq!(RailsEnv::from_env(&env(&[])), RailsEnv::Production);
        assert_eq!(
            RailsEnv::from_env(&env(&[("RAILS_ENV", "test")])),
            RailsEnv::Test
        );
        assert_eq!(
            RailsEnv::from_env(&env(&[("RAILS_ENV", "production")])),
            RailsEnv::Production
        );
        assert_eq!(
            require_rails_env(&env(&[("RAILS_ENV", "production")])),
            Ok(RailsEnv::Production)
        );
        assert_eq!(
            require_rails_env(&env(&[("RAILS_ENV", "test")])),
            Ok(RailsEnv::Test)
        );
        for unsupported in ["development", "staging", ""] {
            assert_eq!(
                require_rails_env(&env(&[("RAILS_ENV", unsupported)])),
                Err(InvalidRailsEnv::Unsupported(unsupported.to_owned())),
                "{unsupported:?}"
            );
        }
        assert_eq!(require_rails_env(&env(&[])), Ok(RailsEnv::Production));
        let mut unset = env(&[]);
        with_default_rails_env(&mut unset);
        assert_eq!(get(&unset, "RAILS_ENV"), Some("production"));
        let mut set = env(&[("RAILS_ENV", "test")]);
        with_default_rails_env(&mut set);
        assert_eq!(get(&set, "RAILS_ENV"), Some("test"));
        assert_eq!(
            InvalidRailsEnv::Unsupported("development".to_owned()).to_string(),
            "RAILS_ENV is \"development\", but Fastodon runs only as \"production\" or \"test\"."
        );
    }

    #[test]
    fn dotenv_file_precedence_matches_the_rails_integration() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join(".env.production.local"),
            "FIRST=local-production\nORDER=first\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join(".env.local"),
            "ORDER=second\nSECOND=$FIRST/two\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join(".env.production"),
            "ORDER=third\nTHIRD=three\n",
        )
        .unwrap();
        std::fs::write(root.path().join(".env"), "ORDER=fourth\nPROCESS=file\n").unwrap();
        let loaded = load_dotenv(
            env(&[("PROCESS", "inherited")]),
            root.path(),
            RailsEnv::Production,
        )
        .unwrap();
        assert_eq!(
            loaded.get("FIRST").map(String::as_str),
            Some("local-production")
        );
        assert_eq!(loaded.get("ORDER").map(String::as_str), Some("first"));
        assert_eq!(
            loaded.get("SECOND").map(String::as_str),
            Some("local-production/two")
        );
        assert_eq!(loaded.get("THIRD").map(String::as_str), Some("three"));
        assert_eq!(loaded.get("PROCESS").map(String::as_str), Some("inherited"));
    }

    #[test]
    fn test_mode_skips_dotenv_local() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(".env.local"), "VALUE=wrong\n").unwrap();
        std::fs::write(root.path().join(".env.test"), "VALUE=right\n").unwrap();
        let loaded = load_dotenv(Env::new(), root.path(), RailsEnv::Test).unwrap();
        assert_eq!(loaded.get("VALUE").map(String::as_str), Some("right"));
    }

    #[test]
    fn parser_handles_exports_substitutions_and_commands() {
        let parsed = parse_dotenv(
            "BASE=example\nURL=https://$BASE/${REFERENCE}\nLITERAL='${BASE}'\nCOMMAND=$(printf hi)\nCHILD=$(printenv INHERITED)\nEMPTY=$()\nDOTENV_LINEBREAK_MODE=modern\nMODERN=\"a\\nb\"\néKEY=ignored\n\u{a0}SPACED=ignored\nexport BASE\n",
            &env(&[
                ("REFERENCE", "path"),
                ("INHERITED", "available"),
                ("DOTENV_LINEBREAK_MODE", "legacy"),
            ]),
        )
        .unwrap();
        assert_eq!(
            parsed.get("URL").map(String::as_str),
            Some("https://example/path")
        );
        assert_eq!(parsed.get("LITERAL").map(String::as_str), Some("${BASE}"));
        assert_eq!(parsed.get("COMMAND").map(String::as_str), Some("hi"));
        assert_eq!(parsed.get("CHILD").map(String::as_str), Some("available"));
        assert_eq!(parsed.get("EMPTY").map(String::as_str), Some("$()"));
        assert_eq!(
            parsed.get("DOTENV_LINEBREAK_MODE").map(String::as_str),
            Some("modern")
        );
        assert_eq!(parsed.get("MODERN").map(String::as_str), Some("a\\nb"));
        assert!(!parsed.contains_key("éKEY"));
        assert!(!parsed.contains_key("SPACED"));
        assert!(matches!(
            parse_dotenv("export MISSING", &Env::new()),
            Err(DotenvError::UnsetExport(_))
        ));
    }
}
