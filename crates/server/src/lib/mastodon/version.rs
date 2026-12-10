pub const MAJOR: u32 = 5;
pub const MINOR: u32 = 0;
pub const PATCH: u32 = 0;

pub const MASTODON_API_VERSION: u32 = 12;

fn numeric() -> String {
    format!("{MAJOR}.{MINOR}.{PATCH}")
}

pub fn to_s(prerelease: &str, build_metadata: &str) -> String {
    let mut out = numeric();
    let prerelease = if is_blank(prerelease) {
        env!("CARGO_PKG_VERSION_PRE")
    } else {
        prerelease
    };
    if !is_blank(prerelease) {
        out.push('-');
        out.push_str(prerelease);
    }
    if !is_blank(build_metadata) {
        out.push('+');
        out.push_str(build_metadata);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Num(u128),
    Str(String),
}

impl Ord for Segment {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering::{Greater, Less};
        use Segment::{Num, Str};
        match (self, other) {
            (Num(a), Num(b)) => a.cmp(b),
            (Str(a), Str(b)) => a.cmp(b),
            (Str(_), Num(_)) => Less,
            (Num(_), Str(_)) => Greater,
        }
    }
}

impl PartialOrd for Segment {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone)]
pub struct GemVersion {
    normalized: String,
    canonical: Vec<Segment>,
}

impl PartialEq for GemVersion {
    fn eq(&self, other: &Self) -> bool {
        self.canonical == other.canonical
    }
}

impl Eq for GemVersion {}

impl GemVersion {
    pub fn parse(version: &str) -> Self {
        let normalized = version.trim().replace('-', ".pre.");
        let mut segments: Vec<Segment> = Vec::new();
        let bytes = normalized.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b.is_ascii_digit() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let value = normalized[start..i].parse::<u128>().unwrap_or(u128::MAX);
                segments.push(Segment::Num(value));
            } else if b.is_ascii_alphabetic() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                segments.push(Segment::Str(normalized[start..i].to_owned()));
            } else {
                i += 1;
            }
        }
        Self {
            normalized,
            canonical: Self::canonicalize(segments),
        }
    }

    fn canonicalize(segments: Vec<Segment>) -> Vec<Segment> {
        let string_start = segments
            .iter()
            .position(|s| matches!(s, Segment::Str(_)))
            .unwrap_or(segments.len());
        let (numeric, strings) = segments.split_at(string_start);
        let mut numeric = numeric.to_vec();
        while matches!(numeric.last(), Some(Segment::Num(0))) {
            numeric.pop();
        }
        numeric.extend_from_slice(strings);
        numeric
    }

    pub fn to_string_normalized(&self) -> &str {
        &self.normalized
    }

    pub fn is_prerelease(&self) -> bool {
        self.canonical.iter().any(|s| matches!(s, Segment::Str(_)))
    }
}

impl Ord for GemVersion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering::Equal;
        let zero = Segment::Num(0);
        let limit = self.canonical.len().max(other.canonical.len());
        for i in 0..limit {
            let lhs = self.canonical.get(i).unwrap_or(&zero);
            let rhs = other.canonical.get(i).unwrap_or(&zero);
            let ordering = lhs.cmp(rhs);
            if ordering != Equal {
                return ordering;
            }
        }
        Equal
    }
}

impl PartialOrd for GemVersion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub fn gem_version(prerelease: &str, build_metadata: &str) -> GemVersion {
    let full = to_s(prerelease, build_metadata);
    let base = full.split('+').next().unwrap_or(&full);
    GemVersion::parse(base)
}

pub fn source_base_url(base_url: Option<&str>, repository: &str) -> String {
    match base_url {
        Some(base) => base.to_owned(),
        None => format!("https://github.com/{repository}"),
    }
}

pub fn source_url(base_url: Option<&str>, repository: &str, tag: Option<&str>) -> String {
    let base = source_base_url(base_url, repository);
    match tag {
        Some(tag) => format!("{base}/tree/{tag}"),
        None => base,
    }
}

use crate::vendor::ruby_string::is_blank;
use std::collections::BTreeMap;

pub type Env = BTreeMap<String, String>;

pub const HTTP_USER_AGENT: &str = "http.rb/5.3.1";

pub const DEFAULT_REPOSITORY: &str = "mastodon/mastodon";

fn env_get<'a>(env: &'a Env, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str)
}

pub fn prerelease(env: &Env) -> String {
    match env_get(env, "MASTODON_VERSION_PRERELEASE") {
        Some(value) if !is_blank(value) => value.to_owned(),
        _ => env!("CARGO_PKG_VERSION_PRE").to_owned(),
    }
}

pub fn build_metadata(env: &Env) -> Option<String> {
    env_get(env, "MASTODON_VERSION_METADATA").map(str::to_owned)
}

pub fn repository(env: &Env) -> String {
    env_get(env, "GITHUB_REPOSITORY")
        .unwrap_or(DEFAULT_REPOSITORY)
        .to_owned()
}

pub fn source_tag(env: &Env) -> Option<String> {
    env_get(env, "SOURCE_TAG").map(str::to_owned)
}

pub fn source_commit(env: &Env) -> Option<String> {
    env_get(env, "SOURCE_COMMIT").map(str::to_owned)
}

pub fn to_s_from_env(env: &Env) -> String {
    to_s(
        &prerelease(env),
        build_metadata(env).as_deref().unwrap_or(""),
    )
}

pub fn gem_version_from_env(env: &Env) -> GemVersion {
    gem_version(
        &prerelease(env),
        build_metadata(env).as_deref().unwrap_or(""),
    )
}

pub fn source_base_url_from_env(env: &Env) -> String {
    source_base_url(env_get(env, "SOURCE_BASE_URL"), &repository(env))
}

pub fn source_url_from_env(env: &Env) -> String {
    source_url(
        env_get(env, "SOURCE_BASE_URL"),
        &repository(env),
        env_get(env, "SOURCE_TAG"),
    )
}

pub fn user_agent(env: &Env, web_domain: &str, use_https: bool) -> String {
    let scheme = if use_https { "https" } else { "http" };
    format!(
        "Mastodon/{} ({HTTP_USER_AGENT}; +{scheme}://{web_domain}/)",
        to_s_from_env(env)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn plain_version() {
        assert_eq!(to_s("", ""), "5.0.0");
    }

    #[test]
    fn prerelease_and_metadata() {
        assert_eq!(to_s("beta1", ""), "5.0.0-beta1");
        assert_eq!(to_s("", "nightly"), "5.0.0+nightly");
        assert_eq!(to_s("rc2", "abc123"), "5.0.0-rc2+abc123");
    }

    const GEM_CORPUS: [&str; 23] = [
        "4.7.0-rc.3",
        "4.7.0-beta1",
        "4.7.0-beta2",
        "4.7.0-rc.1",
        "4.7.0-rc.2",
        "4.6.2",
        "4.7.0",
        "4.7.0.pre.beta1",
        "4.6.0",
        "4.6",
        "4",
        "1.0.0",
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-alpha.beta",
        "1.0.0-beta",
        "1.0.0-rc.1",
        "1.0.0-alpha1",
        "1.0.10",
        "1.0.2",
        "2.0",
        "1.0.0.0",
        "1.0",
    ];

    const GEM_MATRIX: [&str; 23] = [
        "0 1 1 1 1 1 -1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 0 -1 -1 -1 1 -1 0 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 1 0 -1 -1 1 -1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 1 1 0 -1 1 -1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 1 1 1 0 1 -1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 -1 -1 -1 -1 0 -1 -1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "1 1 1 1 1 1 0 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 0 -1 -1 -1 1 -1 0 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 -1 -1 -1 -1 -1 -1 -1 0 0 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 -1 -1 -1 -1 -1 -1 -1 0 0 1 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 0 1 1 1 1 1 1 1 1 1 1 1 1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 0 1 1 1 1 1 1 -1 -1 -1 0 0",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 0 -1 1 -1 -1 -1 -1 -1 -1 -1 -1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 1 0 1 -1 -1 0 -1 -1 -1 -1 -1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 0 -1 -1 -1 -1 -1 -1 -1 -1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 1 1 1 0 -1 1 -1 -1 -1 -1 -1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 1 1 1 1 0 1 -1 -1 -1 -1 -1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 1 0 1 -1 -1 0 -1 -1 -1 -1 -1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 1 1 1 1 1 1 1 0 1 -1 1 1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 1 1 1 1 1 1 1 -1 0 -1 1 1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 1 1 1 1 1 1 1 1 1 0 1 1",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 0 1 1 1 1 1 1 -1 -1 -1 0 0",
        "-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 0 1 1 1 1 1 1 -1 -1 -1 0 0",
    ];

    #[test]
    fn gem_version_comparison_matches_rubygems() {
        use std::cmp::Ordering;
        let parsed: Vec<GemVersion> = GEM_CORPUS.iter().map(|s| GemVersion::parse(s)).collect();
        for (row, expected) in GEM_MATRIX.iter().enumerate() {
            let signs: Vec<i32> = expected.split(' ').map(|t| t.parse().unwrap()).collect();
            for (col, &sign) in signs.iter().enumerate() {
                let got = match parsed[row].cmp(&parsed[col]) {
                    Ordering::Less => -1,
                    Ordering::Equal => 0,
                    Ordering::Greater => 1,
                };
                assert_eq!(
                    got, sign,
                    "cmp({:?}, {:?})",
                    GEM_CORPUS[row], GEM_CORPUS[col]
                );
            }
        }
    }

    #[test]
    fn gem_version_normalization_and_segments() {
        assert_eq!(
            GemVersion::parse("4.6.3-beta1").to_string_normalized(),
            "4.6.3.pre.beta1"
        );
        assert!(GemVersion::parse("4.6.3-beta1").is_prerelease());
        assert!(!GemVersion::parse("4.6.3").is_prerelease());
        assert_eq!(GemVersion::parse("1.0.0"), GemVersion::parse("1.0"));
        assert_eq!(GemVersion::parse("1.0.0.0"), GemVersion::parse("1.0"));
        assert_eq!(
            GemVersion::parse("4.6.3.pre.beta1"),
            GemVersion::parse("4.6.3-beta1")
        );
        assert_eq!(
            gem_version("beta1", "nightly"),
            GemVersion::parse("5.0.0-beta1")
        );
        assert_eq!(gem_version("", "meta"), GemVersion::parse("5.0.0"));
    }

    #[test]
    fn config_resolution_matches_rails() {
        let e = env(&[]);
        assert_eq!(prerelease(&e), "");
        assert_eq!(build_metadata(&e), None);
        assert_eq!(repository(&e), "mastodon/mastodon");
        assert_eq!(
            source_base_url_from_env(&e),
            "https://github.com/mastodon/mastodon"
        );
        assert_eq!(source_tag(&e), None);
        assert_eq!(source_commit(&e), None);
        assert_eq!(to_s_from_env(&e), "5.0.0");
        assert_eq!(
            source_url_from_env(&e),
            "https://github.com/mastodon/mastodon"
        );

        assert_eq!(
            to_s_from_env(&env(&[("MASTODON_VERSION_PRERELEASE", "beta1")])),
            "5.0.0-beta1"
        );
        assert_eq!(
            to_s_from_env(&env(&[("MASTODON_VERSION_PRERELEASE", "")])),
            "5.0.0"
        );
        assert_eq!(
            to_s_from_env(&env(&[("MASTODON_VERSION_METADATA", "nightly")])),
            "5.0.0+nightly"
        );
        assert_eq!(
            repository(&env(&[("GITHUB_REPOSITORY", "me/fork")])),
            "me/fork"
        );
        assert_eq!(
            source_base_url_from_env(&env(&[("GITHUB_REPOSITORY", "me/fork")])),
            "https://github.com/me/fork"
        );
        assert_eq!(
            source_base_url_from_env(&env(&[("SOURCE_BASE_URL", "https://git.ex/r")])),
            "https://git.ex/r"
        );
        assert_eq!(
            source_url_from_env(&env(&[("SOURCE_TAG", "v1")])),
            "https://github.com/mastodon/mastodon/tree/v1"
        );
        assert_eq!(
            source_commit(&env(&[("SOURCE_COMMIT", "abc")])),
            Some("abc".to_owned())
        );
    }

    #[test]
    fn user_agent_matches_rails() {
        let e = env(&[]);
        assert_eq!(
            user_agent(&e, "web.example.com", true),
            "Mastodon/5.0.0 (http.rb/5.3.1; +https://web.example.com/)"
        );
        assert_eq!(
            user_agent(&e, "example.com", false),
            "Mastodon/5.0.0 (http.rb/5.3.1; +http://example.com/)"
        );
    }

    #[test]
    fn source_urls() {
        assert_eq!(
            source_url(None, "mastodon/mastodon", None),
            "https://github.com/mastodon/mastodon"
        );
        assert_eq!(
            source_url(None, "me/fork", Some("v1.2")),
            "https://github.com/me/fork/tree/v1.2"
        );
        assert_eq!(
            source_base_url(Some("https://git.example/repo"), "ignored"),
            "https://git.example/repo"
        );
    }
}
