pub fn tsv(path: &str) -> Vec<Vec<String>> {
    tsv_with(path, str::to_owned)
}

pub fn tsv_with(path: &str, cell: impl Fn(&str) -> String) -> Vec<Vec<String>> {
    read(path)
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.split('\t').map(&cell).collect())
        .collect()
}

pub fn tsv_commented(path: &str) -> Vec<Vec<String>> {
    read(path)
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

pub fn json_lines(path: &str) -> Vec<serde_json::Value> {
    read(path)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{path}: {error} — regenerate the fixtures"))
}

pub fn unhex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).expect("valid hex"))
        .collect()
}

pub fn unhex_text(hex: &str) -> String {
    String::from_utf8(unhex(hex)).expect("fixtures are valid UTF-8")
}

pub fn optional_text(cell: &str) -> Option<String> {
    (cell != "NIL").then(|| unhex_text(cell))
}

pub fn boolean_tf(cell: &str) -> bool {
    match cell {
        "T" => true,
        "F" => false,
        other => panic!("expected a boolean cell, got {other:?}"),
    }
}

pub fn boolean(cell: &str) -> bool {
    match cell {
        "true" => true,
        "false" => false,
        other => panic!("expected a boolean cell, got {other:?}"),
    }
}

pub fn unescape(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    let mut chars = cell.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            other => panic!("unknown escape \\{other:?}"),
        }
    }
    out
}

pub fn unescape_lenient(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    let mut chars = cell.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
