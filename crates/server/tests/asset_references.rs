//! Every asset the code names exists. A frontend file it looks up in the Vite manifest is in
//! `app/`, a `public/` file is in `public/`, and nothing names a built file by its `/packs/` path:
//! the build fingerprints its files, so only the manifest knows their paths.

use std::path::{Path, PathBuf};

/// Built paths the code may name: the mailer layout's stylesheet, which the premailer step looks
/// up in the manifest to inline.
const BUILT_PATHS: &[&str] = &["/packs/styles/entrypoints/mailer.scss"];

/// Root paths with a file extension that are routes, not files in `public/`.
const ROUTES: &[&str] = &["/custom.css", "/favicon.ico", "/manifest.json"];

#[test]
fn every_asset_the_code_names_exists() {
    let root = Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let checks = [
        // Frontend assets, looked up in the manifest: `images/preview.png`.
        (r"^(images|icons|fonts)/\S+\.\w+$", root.join("app/assets")),
        // Stylesheets and entrypoints: `styles/entrypoints/mailer.scss`, `application.ts`.
        (r"^styles/\S+\.s?css$", root.join("app")),
        (r"^[\w-]+\.tsx?$", root.join("app/entrypoints")),
        // Icons inlined from `app/assets`: `400-24px/{icon}.svg`.
        (
            r"^400-24px/\S+\.svg$",
            root.join("app/assets/material-icons"),
        ),
        (
            r"^regular/\S+\.svg$",
            root.join("app/assets/phosphor-icons"),
        ),
        // `public/` files: `/oops.png`.
        (
            r"^/[\w@~.{}/-]+\.(png|svg|jpe?g|gif|ico|webp|ogg|mp3|mp4|woff2?|ttf|css|js|html)$",
            root.join("public"),
        ),
    ]
    .map(|(pattern, base)| (regex::Regex::new(pattern).unwrap(), files(&base), base));

    let mut problems = Vec::new();
    for path in rust_files(&root.join("crates")) {
        let source = std::fs::read_to_string(&path).unwrap();
        let name = path.strip_prefix(root).unwrap().display();
        for literal in non_test_literals(&source) {
            for (index, _) in literal.match_indices("/packs/") {
                let built = &literal[index..];
                if !BUILT_PATHS.iter().any(|allowed| built.starts_with(allowed)) {
                    problems.push(format!("{name}: names the built path {built:.80}"));
                }
            }
            if ROUTES.contains(&literal.as_str()) {
                continue;
            }
            for (pattern, files, base) in &checks {
                if pattern.is_match(&literal) && !files.iter().any(|file| matches(&literal, file)) {
                    problems.push(format!("{name}: {literal} isn't in {}", base.display()));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Whether `literal`, where a `{…}` stands for any one path segment, names `file`.
fn matches(literal: &str, file: &str) -> bool {
    let literal = literal.trim_start_matches('/');
    if !literal.contains('{') {
        return literal == file;
    }
    let pattern = regex::Regex::new(r"\\\{[^}]*\\\}")
        .unwrap()
        .replace_all(&regex::escape(literal), "[^/]+")
        .into_owned();
    regex::Regex::new(&format!("^{pattern}$"))
        .unwrap()
        .is_match(file)
}

/// The files under `base`, as paths relative to it.
fn files(base: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut directories = vec![base.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                directories.push(path);
            } else if let Ok(relative) = path.strip_prefix(base) {
                files.push(relative.to_string_lossy().into_owned());
            }
        }
    }
    files
}

fn rust_files(crates: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap().flatten() {
        let source = entry.path().join("src");
        paths.extend(
            files(&source)
                .into_iter()
                .filter(|file| file.ends_with(".rs"))
                .map(|file| source.join(file)),
        );
    }
    paths
}

enum Token {
    Literal(String),
    Attribute(String),
    Open,
    Close,
    Semicolon,
}

/// The string literals in `source`, but for those in items marked `#[cfg(test)]` or `#[test]`.
fn non_test_literals(source: &str) -> Vec<String> {
    let tokens = tokens(source);
    let mut literals = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Attribute(attribute) if is_test(attribute) => {
                if attribute.starts_with('!') {
                    return Vec::new();
                }
                // The marked item: to the end of its block, or to a `;` before any block.
                let mut depth = 0;
                index += 1;
                while index < tokens.len() {
                    match tokens[index] {
                        Token::Open => depth += 1,
                        Token::Close => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        Token::Semicolon if depth == 0 => break,
                        _ => {}
                    }
                    index += 1;
                }
            }
            Token::Literal(literal) => literals.push(literal.clone()),
            _ => {}
        }
        index += 1;
    }
    literals
}

fn is_test(attribute: &str) -> bool {
    let attribute: String = attribute.split_whitespace().collect();
    let attribute = attribute.trim_start_matches('!');
    attribute == "test"
        || attribute.ends_with("::test")
        || attribute.contains("::test(")
        || (attribute.starts_with("cfg(")
            && attribute.contains("test")
            && !attribute.contains("not(test"))
}

/// Enough of Rust's lexer to find string literals, attributes and braces: it knows comments,
/// strings, raw strings, characters and lifetimes, so braces inside them don't count.
fn tokens(source: &str) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let at = |index: usize| chars.get(index).copied().unwrap_or('\0');
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let current = chars[index];
        let previous_is_word =
            index > 0 && (chars[index - 1].is_alphanumeric() || chars[index - 1] == '_');
        if current == '/' && at(index + 1) == '/' {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
        } else if current == '/' && at(index + 1) == '*' {
            let mut depth = 0;
            while index < chars.len() {
                if chars[index] == '/' && at(index + 1) == '*' {
                    depth += 1;
                    index += 2;
                } else if chars[index] == '*' && at(index + 1) == '/' {
                    depth -= 1;
                    index += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    index += 1;
                }
            }
        } else if !previous_is_word && raw_string(&chars, index).is_some() {
            let (hashes, start) = raw_string(&chars, index).unwrap();
            let mut end = start;
            while end < chars.len()
                && !(chars[end] == '"' && (1..=hashes).all(|offset| at(end + offset) == '#'))
            {
                end += 1;
            }
            tokens.push(Token::Literal(chars[start..end].iter().collect()));
            index = end + 1 + hashes;
        } else if current == '"' || (current == 'b' && !previous_is_word && at(index + 1) == '"') {
            let mut end = index + if current == 'b' { 2 } else { 1 };
            let start = end;
            while end < chars.len() && chars[end] != '"' {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
            tokens.push(Token::Literal(
                chars[start..end.min(chars.len())].iter().collect(),
            ));
            index = end + 1;
        } else if current == '\'' {
            if at(index + 1) == '\\' {
                index += 3;
                while index < chars.len() && chars[index] != '\'' {
                    index += 1;
                }
                index += 1;
            } else if at(index + 2) == '\'' {
                index += 3;
            } else {
                index += 1;
            }
        } else if current == '#'
            && (at(index + 1) == '[' || (at(index + 1) == '!' && at(index + 2) == '['))
        {
            let inner = at(index + 1) == '!';
            let start = index + if inner { 3 } else { 2 };
            let mut end = start;
            let mut depth = 1;
            while end < chars.len() {
                match chars[end] {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    '"' => {
                        end += 1;
                        while end < chars.len() && chars[end] != '"' {
                            end += if chars[end] == '\\' { 2 } else { 1 };
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            let content: String = chars[start..end.min(chars.len())].iter().collect();
            tokens.push(Token::Attribute(if inner {
                format!("!{content}")
            } else {
                content
            }));
            index = end + 1;
        } else {
            match current {
                '{' => tokens.push(Token::Open),
                '}' => tokens.push(Token::Close),
                ';' => tokens.push(Token::Semicolon),
                _ => {}
            }
            index += 1;
        }
    }
    tokens
}

/// At a raw string, `r#"`, or a raw byte string, `br#"`: its `#` count and where its text starts.
fn raw_string(chars: &[char], index: usize) -> Option<(usize, usize)> {
    let mut position = index;
    if chars.get(position) == Some(&'b') {
        position += 1;
    }
    if chars.get(position) != Some(&'r') {
        return None;
    }
    position += 1;
    let hashes = chars[position..].iter().take_while(|&&c| c == '#').count();
    position += hashes;
    (chars.get(position) == Some(&'"')).then_some((hashes, position + 1))
}
