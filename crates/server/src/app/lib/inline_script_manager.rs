use std::collections::HashMap;
use std::sync::Mutex;

/// The scripts in `app/inline`, by name. Deviation: upstream reads
/// `Rails.root/app/javascript/inline/<name>` on first use; the port compiles the repository's
/// copies in, so an installation's copy of that directory is not read. `inline_script_manager_differential`
/// fails when upstream adds a script that is not listed here.
const SCRIPTS: &[(&str, &str)] = &[(
    "theme-selection.js",
    include_str!("../../../../../app/inline/theme-selection.js"),
)];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Invalid inline javascript path: {0}")]
    InvalidPath(String),
    /// Upstream raises `Errno::ENOENT` reading the file.
    #[error("No such inline javascript: {0}")]
    NotFound(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub contents: String,
    pub digest: String,
}

pub fn cleanpath(name: &str) -> String {
    let absolute = name.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for component in name.split('/') {
        match component {
            "" | "." => {}
            ".." => match parts.last() {
                Some(last) if *last != ".." => {
                    parts.pop();
                }
                _ => {
                    if !absolute {
                        parts.push("..");
                    }
                }
            },
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_owned()
    } else {
        joined
    }
}

/// The script's name under the inline directory, as `Pathname#cleanpath` leaves it.
pub fn resolve(name: &str) -> Result<String, Error> {
    let path = cleanpath(name);
    if path.starts_with("..") || path.starts_with('/') || path == "." {
        return Err(Error::InvalidPath(path));
    }
    Ok(path)
}

pub fn render(source: &str) -> Entry {
    let contents = crate::vendor::action_view::javascript_cdata_section(source);
    let digest = crate::vendor::base64::strict_encode64(
        openssl::sha::sha256(contents.as_bytes()).as_slice(),
    );
    Entry { contents, digest }
}

#[derive(Debug, Default)]
pub struct InlineScriptManager {
    cache: Mutex<HashMap<String, Entry>>,
}

impl InlineScriptManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn file(&self, name: &str) -> Result<Entry, Error> {
        if let Some(hit) = self
            .cache
            .lock()
            .expect("the inline script cache is not poisoned")
            .get(name)
        {
            return Ok(hit.clone());
        }
        let entry = self.load_file(name)?;
        self.cache
            .lock()
            .expect("the inline script cache is not poisoned")
            .insert(name.to_owned(), entry.clone());
        Ok(entry)
    }

    fn load_file(&self, name: &str) -> Result<Entry, Error> {
        let path = resolve(name)?;
        let (_, source) = SCRIPTS
            .iter()
            .find(|(script, _)| *script == path)
            .ok_or(Error::NotFound(path))?;
        Ok(render(source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanpath_matches_ruby_pathname() {
        for (input, expected) in [
            ("theme-selection.js", "theme-selection.js"),
            ("./a.js", "a.js"),
            ("a/./b.js", "a/b.js"),
            ("a/../b.js", "b.js"),
            ("../etc/passwd", "../etc/passwd"),
            ("a/../../b", "../b"),
            ("/etc/passwd", "/etc/passwd"),
            ("", "."),
            (".", "."),
            ("..", ".."),
            ("a//b", "a/b"),
            ("a/b/../..", "."),
            ("a/b/../../..", ".."),
            ("sub/dir/x.js", "sub/dir/x.js"),
            ("./../x", "../x"),
            ("a/.././b", "b"),
        ] {
            assert_eq!(cleanpath(input), expected, "{input}");
        }
    }

    #[test]
    fn a_path_that_escapes_the_inline_directory_is_refused() {
        assert!(resolve("../etc/passwd").is_err());
        assert!(resolve("a/../../b").is_err());
        assert!(resolve("/etc/passwd").is_err());
        assert!(resolve("").is_err());
        assert_eq!(
            resolve("./theme-selection.js").unwrap(),
            "theme-selection.js"
        );
        assert_eq!(resolve("sub/dir/x.js").unwrap(), "sub/dir/x.js");
    }

    #[test]
    fn a_script_is_found_by_its_clean_path() {
        let manager = InlineScriptManager::new();
        let entry = manager.file("theme-selection.js").unwrap();
        assert_eq!(manager.file("a/../theme-selection.js").unwrap(), entry);
        assert!(matches!(
            manager.file("missing.js"),
            Err(Error::NotFound(name)) if name == "missing.js"
        ));
        assert!(matches!(
            manager.file("../theme-selection.js"),
            Err(Error::InvalidPath(_))
        ));
    }

    #[test]
    fn the_rendered_entry_matches_the_rails_helpers() {
        let entry = render("console.log(1);");
        assert_eq!(entry.contents, "\n//<![CDATA[\nconsole.log(1);\n//]]>\n");
        assert_eq!(entry.digest, {
            let digest = openssl::sha::sha256(entry.contents.as_bytes());
            crate::vendor::base64::strict_encode64(digest.as_slice())
        });

        let escaped = render("var x = \"]]>\";");
        assert!(escaped.contents.contains("]]]]><![CDATA[>"));
        assert!(!escaped.contents.contains("\"]]>\";"));
    }
}
