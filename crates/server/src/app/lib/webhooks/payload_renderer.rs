use crate::vendor::ruby_coerce;
use crate::vendor::ruby_json::{self, GeneratorError, Node, ParseError};
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Name(String),
    Index { value: String, as_long: Option<i64> },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DocumentError {
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error("undefined method 'with_indifferent_access' for {0}")]
    NotAnObject(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GetError {
    #[error("wrong number of arguments (given 0, expected 1+)")]
    EmptyPath,
    #[error("{0} does not have #dig method")]
    NotDiggable(&'static str),
    #[error("no implicit conversion of String into Integer")]
    ArrayNameIndex,
    #[error("bignum too big to convert into 'long'")]
    ArrayBignumIndex,
    #[error(transparent)]
    Generator(#[from] GeneratorError),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expression {
    pub begin: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocumentTraverser {
    entries: Vec<(String, Node)>,
}

impl DocumentTraverser {
    pub fn new(document: Node) -> Result<Self, DocumentError> {
        match document {
            Node::Object(entries) => Ok(Self { entries }),
            other => Err(DocumentError::NotAnObject(receiver_description(&other))),
        }
    }

    pub fn get(&self, path: &str) -> Result<String, GetError> {
        let value = self.dig(&parse_path(path))?;
        let string = ruby_json::generate(value.unwrap_or(&Node::Null))?;

        if matches!(value, Some(Node::Str(_))) {
            Ok(string[1..string.len() - 1].to_owned())
        } else {
            Ok(string)
        }
    }

    pub fn dig(&self, segments: &[Segment]) -> Result<Option<&Node>, GetError> {
        let Some((first, rest)) = segments.split_first() else {
            return Err(GetError::EmptyPath);
        };

        let mut current = object_lookup(&self.entries, first);

        for segment in rest {
            let Some(node) = current else {
                return Ok(None);
            };
            current = match node {
                Node::Object(entries) => object_lookup(entries, segment),
                Node::Array(items) => array_lookup(items, segment)?,
                other => return Err(GetError::NotDiggable(class_name(other))),
            };
        }

        Ok(current)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PayloadRenderer {
    document: DocumentTraverser,
}

impl PayloadRenderer {
    pub fn new(json: &str) -> Result<Self, DocumentError> {
        Ok(Self {
            document: DocumentTraverser::new(ruby_json::parse(json)?)?,
        })
    }

    pub fn traverser(&self) -> &DocumentTraverser {
        &self.document
    }

    pub fn render(&self, template: &str) -> String {
        let mut out = String::with_capacity(template.len());
        let mut cursor = 0usize;

        for (start, end) in scan_byte_ranges(template) {
            out.push_str(&template[cursor..start]);
            let path = &template[start + 2..end - 2];
            out.push_str(
                &self
                    .document
                    .get(path)
                    .unwrap_or_else(|_| "null".to_owned()),
            );
            cursor = end;
        }

        out.push_str(&template[cursor..]);
        out
    }
}

fn receiver_description(node: &Node) -> &'static str {
    match node {
        Node::Null => "nil",
        Node::Bool(true) => "true",
        Node::Bool(false) => "false",
        Node::Int(_) => "an instance of Integer",
        Node::Float(_) => "an instance of Float",
        Node::Str(_) => "an instance of String",
        Node::Array(_) => "an instance of Array",
        Node::Object(_) => "an instance of Hash",
    }
}

fn class_name(node: &Node) -> &'static str {
    match node {
        Node::Null => "NilClass",
        Node::Bool(true) => "TrueClass",
        Node::Bool(false) => "FalseClass",
        Node::Int(_) => "Integer",
        Node::Float(_) => "Float",
        Node::Str(_) => "String",
        Node::Array(_) => "Array",
        Node::Object(_) => "Hash",
    }
}

fn object_lookup<'a>(entries: &'a [(String, Node)], segment: &Segment) -> Option<&'a Node> {
    let Segment::Name(name) = segment else {
        return None;
    };
    entries
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
        .filter(|value| !matches!(value, Node::Null))
}

fn array_lookup<'a>(items: &'a [Node], segment: &Segment) -> Result<Option<&'a Node>, GetError> {
    match segment {
        Segment::Name(_) => Err(GetError::ArrayNameIndex),
        Segment::Index { as_long: None, .. } => Err(GetError::ArrayBignumIndex),
        Segment::Index {
            as_long: Some(index),
            ..
        } => {
            let resolved = if *index < 0 {
                usize::try_from(items.len() as i64 + *index).ok()
            } else {
                usize::try_from(*index).ok()
            };
            Ok(resolved
                .and_then(|position| items.get(position))
                .filter(|value| !matches!(value, Node::Null)))
        }
    }
}

pub fn parse_path(path: &str) -> Vec<Segment> {
    path.split('.')
        .filter_map(|segment| {
            if segment.bytes().any(|byte| byte.is_ascii_digit()) {
                let value = ruby_coerce::to_i_decimal(segment);
                let as_long = value.parse::<i64>().ok();
                Some(Segment::Index { value, as_long })
            } else if is_blank(segment) {
                None
            } else {
                Some(Segment::Name(segment.to_owned()))
            }
        })
        .collect()
}

pub fn is_property_char(character: char) -> bool {
    character.is_ascii_alphabetic()
        || character == '_'
        || character == '\u{17f}'
        || character == '\u{212a}'
}

pub fn scan(template: &str) -> Vec<Expression> {
    let chars: Vec<char> = template.chars().collect();
    let mut out = Vec::new();
    let mut index = 0usize;

    while index < chars.len() {
        match match_expression(&chars, index) {
            Some(end) => {
                out.push(Expression {
                    begin: index,
                    text: chars[index..end].iter().collect(),
                });
                index = end;
            }
            None => index += 1,
        }
    }

    out
}

fn scan_byte_ranges(template: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = template.chars().collect();
    let mut offsets: Vec<usize> = template.char_indices().map(|(offset, _)| offset).collect();
    offsets.push(template.len());

    let mut out = Vec::new();
    let mut index = 0usize;

    while index < chars.len() {
        match match_expression(&chars, index) {
            Some(end) => {
                out.push((offsets[index], offsets[end]));
                index = end;
            }
            None => index += 1,
        }
    }

    out
}

fn match_expression(chars: &[char], start: usize) -> Option<usize> {
    let length = chars.len();

    if start + 1 >= length || chars[start] != '{' || chars[start + 1] != '{' {
        return None;
    }

    let mut cursor = start + 2;
    let name_start = cursor;
    while cursor < length && is_property_char(chars[cursor]) {
        cursor += 1;
    }
    if cursor == name_start {
        return None;
    }

    while cursor < length && chars[cursor] == '.' {
        let after_dot = cursor + 1;
        let mut segment_end = after_dot;

        if after_dot < length && is_property_char(chars[after_dot]) {
            while segment_end < length && is_property_char(chars[segment_end]) {
                segment_end += 1;
            }
        } else if after_dot < length && chars[after_dot].is_ascii_digit() {
            while segment_end < length && chars[segment_end].is_ascii_digit() {
                segment_end += 1;
            }
        } else {
            break;
        }

        cursor = segment_end;
    }

    if cursor + 1 < length && chars[cursor] == '}' && chars[cursor + 1] == '}' {
        Some(cursor + 2)
    } else {
        None
    }
}
