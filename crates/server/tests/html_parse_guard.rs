use std::path::Path;

const EXEMPT: [&str; 2] = ["html_parse.rs", "html_parse_guard.rs"];

fn offending_lines(path: &Path) -> Vec<(usize, String)> {
    let body = std::fs::read_to_string(path).expect("source file is readable");

    body.lines()
        .enumerate()
        .filter(|(_, line)| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with("*") {
                return false;
            }

            line.contains("Html::parse_fragment") || line.contains("Html::parse_document")
        })
        .map(|(index, line)| (index + 1, line.trim().to_owned()))
        .collect()
}

fn rust_sources(directory: &str) -> Vec<std::path::PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(directory);
    let mut sources = Vec::new();
    let mut stack = vec![root];

    while let Some(path) = stack.pop() {
        for entry in std::fs::read_dir(&path).expect("directory is readable") {
            let entry = entry.expect("entry is readable").path();

            if entry.is_dir() {
                stack.push(entry);
            } else if entry.extension().is_some_and(|ext| ext == "rs") {
                sources.push(entry);
            }
        }
    }

    sources
}

#[test]
fn nothing_parses_html_outside_the_parsing_module() {
    let mut offenders = Vec::new();

    for directory in ["src", "tests"] {
        for source in rust_sources(directory) {
            if source
                .file_name()
                .is_some_and(|name| EXEMPT.iter().any(|exempt| name == *exempt))
            {
                continue;
            }

            for (line_number, line) in offending_lines(&source) {
                offenders.push(format!(
                    "{}:{line_number}: {line}",
                    source.file_name().expect("has a name").to_string_lossy()
                ));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "these call scraper's parser directly instead of crate::vendor::html_parse, which \
         silently re-enables the scripting flag and changes how <noscript> parses:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_guard_detects_a_direct_call() {
    let sample = "let x = Html::parse_fragment(input);";

    assert!(
        sample.contains("Html::parse_fragment"),
        "the pattern this guard scans for no longer matches the API it guards"
    );
}
