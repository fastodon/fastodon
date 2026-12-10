#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MalformedCsvError {
    pub message: String,
}

impl std::fmt::Display for MalformedCsvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for MalformedCsvError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub skip_blanks: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { skip_blanks: true }
    }
}

pub fn parse(source: &str, options: Options) -> Result<Vec<Vec<String>>, MalformedCsvError> {
    let mut rows = Vec::new();
    let chars: Vec<char> = source.chars().collect();
    let mut index = 0usize;

    while index < chars.len() {
        let (row, next, blank) = parse_row(&chars, index, rows.len() + 1)?;
        index = next;
        if blank && options.skip_blanks {
            continue;
        }
        rows.push(row);
    }

    Ok(rows)
}

fn parse_row(
    chars: &[char],
    start: usize,
    line: usize,
) -> Result<(Vec<String>, usize, bool), MalformedCsvError> {
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut index = start;
    let mut any_char = false;

    while index < chars.len() {
        let character = chars[index];
        match character {
            '"' => {
                any_char = true;
                index += 1;
                loop {
                    let Some(inner) = chars.get(index) else {
                        return Err(MalformedCsvError {
                            message: format!("Unclosed quoted field in line {line}."),
                        });
                    };
                    if *inner == '"' {
                        if chars.get(index + 1) == Some(&'"') {
                            field.push('"');
                            index += 2;
                            continue;
                        }
                        index += 1;
                        break;
                    }
                    field.push(*inner);
                    index += 1;
                }
                match chars.get(index) {
                    None | Some(',') | Some('\n') => {}
                    Some('\r') if chars.get(index + 1) == Some(&'\n') => {}
                    Some(_) => {
                        return Err(MalformedCsvError {
                            message: format!(
                                "Any value after quoted field isn't allowed in line {line}."
                            ),
                        });
                    }
                }
            }
            ',' => {
                any_char = true;
                fields.push(std::mem::take(&mut field));
                index += 1;
            }
            '\r' if chars.get(index + 1) == Some(&'\n') => {
                index += 2;
                fields.push(std::mem::take(&mut field));
                return Ok((fields, index, !any_char));
            }
            '\n' => {
                index += 1;
                fields.push(std::mem::take(&mut field));
                return Ok((fields, index, !any_char));
            }
            other => {
                any_char = true;
                field.push(other);
                index += 1;
            }
        }
    }

    fields.push(field);
    Ok((fields, index, !any_char))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub headers: Option<Vec<String>>,
    pub rows: Vec<Vec<String>>,
}

pub fn parse_with_headers(
    source: &str,
    options: Options,
    forced_headers: Option<&[String]>,
) -> Result<Table, MalformedCsvError> {
    let mut rows = parse(source, options)?;
    match forced_headers {
        Some(headers) => Ok(Table {
            headers: Some(headers.to_vec()),
            rows,
        }),
        None => {
            if rows.is_empty() {
                return Ok(Table {
                    headers: None,
                    rows,
                });
            }
            let headers = rows.remove(0);
            Ok(Table {
                headers: Some(headers),
                rows,
            })
        }
    }
}

pub fn row_to_pairs(headers: &[String], row: &[String]) -> Vec<(Option<String>, Option<String>)> {
    let width = headers.len().max(row.len());
    (0..width)
        .map(|index| (headers.get(index).cloned(), row.get(index).cloned()))
        .collect()
}

pub fn generate(rows: &[Vec<Option<String>>]) -> String {
    let mut output = String::new();
    for row in rows {
        for (index, field) in row.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            if let Some(field) = field {
                if field.is_empty() || field.contains([',', '"', '\n', '\r']) {
                    output.push('"');
                    output.push_str(&field.replace('"', "\"\""));
                    output.push('"');
                } else {
                    output.push_str(field);
                }
            }
        }
        output.push('\n');
    }
    output
}

#[cfg(test)]
mod tests {
    use super::generate;

    #[test]
    fn generate_matches_ruby_field_quoting_and_nil_encoding() {
        let rows = vec![
            vec![
                Some("plain".to_owned()),
                Some("with,comma".to_owned()),
                Some("with\"quote".to_owned()),
                None,
                Some(String::new()),
            ],
            vec![
                Some("line\nbreak".to_owned()),
                Some("carriage\rreturn".to_owned()),
            ],
        ];
        assert_eq!(
            generate(&rows),
            "plain,\"with,comma\",\"with\"\"quote\",,\"\"\n\"line\nbreak\",\"carriage\rreturn\"\n"
        );
    }
}
