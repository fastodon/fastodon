use indexmap::IndexMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerializeError;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Integer(i64),
    Decimal(f64),
    String(String),
    Token(String),
    ByteSequence(Vec<u8>),
    Boolean(bool),
}

pub type Parameters = IndexMap<String, Value>;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub value: Value,
    pub parameters: Parameters,
}

impl Item {
    pub fn bare(value: Value) -> Self {
        Item {
            value,
            parameters: Parameters::new(),
        }
    }

    pub fn to_s(&self) -> Result<String, SerializeError> {
        Ok(format!(
            "{}{}",
            serialize_bare_item(&self.value)?,
            serialize_parameters(&self.parameters)?
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InnerList {
    pub value: Vec<Item>,
    pub parameters: Parameters,
}

impl InnerList {
    pub fn to_s(&self) -> Result<String, SerializeError> {
        let mut members = Vec::with_capacity(self.value.len());
        for item in &self.value {
            members.push(serialize_item(&Member::Item(item.clone()))?);
        }
        Ok(format!(
            "({}){}",
            members.join(" "),
            serialize_parameters(&self.parameters)?
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Member {
    Bare(Value),
    Item(Item),
    InnerList(InnerList),
}

pub type Dictionary = IndexMap<String, Member>;

pub fn serialize_key(input: &str) -> Result<String, SerializeError> {
    let mut chars = input.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c == '*' => {}
        _ => return Err(SerializeError),
    }
    if !chars
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.' | '*'))
    {
        return Err(SerializeError);
    }
    Ok(input.to_string())
}

pub fn serialize_bare_item(input: &Value) -> Result<String, SerializeError> {
    match input {
        Value::Integer(n) => {
            if (*n as i128).abs() >= 1_000_000_000_000_000 {
                return Err(SerializeError);
            }
            Ok(n.to_string())
        }
        Value::Decimal(f) => {
            let x = round_half_even_3(*f);
            if x.abs() >= 1_000_000_000_000.0 {
                return Err(SerializeError);
            }
            Ok(ruby_float_to_s(x))
        }
        Value::String(s) => {
            if !s.chars().all(|c| ('\u{20}'..='\u{7e}').contains(&c)) {
                return Err(SerializeError);
            }
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            for c in s.chars() {
                if c == '\\' || c == '"' {
                    out.push('\\');
                }
                out.push(c);
            }
            out.push('"');
            Ok(out)
        }
        Value::ByteSequence(bytes) => Ok(format!(
            ":{}:",
            crate::vendor::base64::strict_encode64(bytes)
        )),
        Value::Token(t) => {
            let mut chars = t.chars();
            match chars.next() {
                Some(c) if c.is_ascii_alphabetic() || c == '*' => {}
                _ => return Err(SerializeError),
            }
            if !chars.all(is_token_char) {
                return Err(SerializeError);
            }
            Ok(t.clone())
        }
        Value::Boolean(true) => Ok("?1".to_string()),
        Value::Boolean(false) => Ok("?0".to_string()),
    }
}

pub fn serialize_parameters(input: &Parameters) -> Result<String, SerializeError> {
    let mut out = String::new();
    for (key, value) in input {
        if *value == Value::Boolean(true) {
            out.push(';');
            out.push_str(&serialize_key(key)?);
        } else {
            out.push(';');
            out.push_str(&serialize_key(key)?);
            out.push('=');
            out.push_str(&serialize_bare_item(value)?);
        }
    }
    Ok(out)
}

pub fn serialize_item(input: &Member) -> Result<String, SerializeError> {
    match input {
        Member::Item(item) => item.to_s(),
        Member::InnerList(list) => list.to_s(),
        Member::Bare(value) => serialize_bare_item(value),
    }
}

fn serialize_item_or_inner_list(input: &Member) -> Result<String, SerializeError> {
    match input {
        Member::InnerList(list) => list.to_s(),
        Member::Item(item) => item.to_s(),
        Member::Bare(value) => serialize_bare_item(value),
    }
}

pub fn serialize_list(input: &[Member]) -> Result<String, SerializeError> {
    let mut parts = Vec::with_capacity(input.len());
    for member in input {
        parts.push(serialize_item_or_inner_list(member)?);
    }
    Ok(parts.join(", "))
}

pub fn serialize_dictionary(input: &Dictionary) -> Result<String, SerializeError> {
    let mut parts = Vec::with_capacity(input.len());
    for (key, value) in input {
        let part = match value {
            Member::Bare(Value::Boolean(true)) => serialize_key(key)?,
            Member::Item(item) if item.value == Value::Boolean(true) => {
                format!(
                    "{}{}",
                    serialize_key(key)?,
                    serialize_parameters(&item.parameters)?
                )
            }
            other => format!(
                "{}={}",
                serialize_key(key)?,
                serialize_item_or_inner_list(other)?
            ),
        };
        parts.push(part);
    }
    Ok(parts.join(", "))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Dictionary(Dictionary),
    List(Vec<Member>),
    Item(Item),
    InnerList(InnerList),
    Bare(Value),
}

pub fn serialize(input: &Input) -> Result<Option<String>, SerializeError> {
    match input {
        Input::Dictionary(d) if d.is_empty() => Ok(None),
        Input::List(l) if l.is_empty() => Ok(None),
        Input::Dictionary(d) => serialize_dictionary(d).map(Some),
        Input::List(l) => serialize_list(l).map(Some),
        Input::Item(item) => item.to_s().map(Some),
        Input::InnerList(list) => {
            if list.value.is_empty() {
                serialize_list(&[]).map(Some)
            } else {
                let members: Vec<Member> = list.value.iter().cloned().map(Member::Item).collect();
                serialize_list(&members).map(Some)
            }
        }
        Input::Bare(value) => serialize_bare_item(value).map(Some),
    }
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '!' | '#'
                | '$'
                | '%'
                | '&'
                | '\''
                | '*'
                | '+'
                | '-'
                | '.'
                | '^'
                | '_'
                | '`'
                | '|'
                | '~'
                | ':'
                | '/'
        )
}

fn round_half_even_3(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let s = 1000.0_f64;
    let u = x.trunc();
    let v = x - u;
    let us = u * s;
    let vs = v * s;

    let result = if x > 0.0 {
        let f = vs.floor();
        let uf = us + f;
        let d = vs - f;
        let d = if d > 0.5 {
            1.0
        } else if d == 0.5 || ((uf + 0.5) / s) <= x {
            if uf % 2.0 == 0.0 {
                0.0
            } else {
                1.0
            }
        } else {
            0.0
        };
        f + d
    } else if x < 0.0 {
        let f = vs.ceil();
        let uf = us + f;
        let d = f - vs;
        let d = if d > 0.5 {
            1.0
        } else if d == 0.5 || ((uf - 0.5) / s) >= x {
            if uf % 2.0 == 0.0 {
                0.0
            } else {
                1.0
            }
        } else {
            0.0
        };
        f - d
    } else {
        return x;
    };

    (us + result) / s
}

fn ruby_float_to_s(x: f64) -> String {
    let mut s = format!("{x}");
    if !s.contains('.') && !s.contains('e') && !s.contains("inf") && !s.contains("NaN") {
        s.push_str(".0");
    }
    s
}

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
}

type PResult<T> = Result<T, ParseError>;

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Parser {
            input: input.as_bytes(),
            pos: 0,
        }
    }

    fn eos(&self) -> bool {
        self.pos >= self.input.len()
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn check(&self, f: impl Fn(u8) -> bool) -> bool {
        self.peek().is_some_and(f)
    }

    fn scan_byte(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_byte(&mut self, b: u8) -> PResult<()> {
        if self.scan_byte(b) {
            Ok(())
        } else {
            Err(ParseError)
        }
    }

    fn scan_while(&mut self, f: impl Fn(u8) -> bool) -> &'a [u8] {
        let start = self.pos;
        while self.check(&f) {
            self.pos += 1;
        }
        &self.input[start..self.pos]
    }

    fn consume_sp(&mut self) {
        self.scan_while(|b| b == b' ');
    }

    fn consume_ows(&mut self) {
        self.scan_while(|b| b == b' ' || b == b'\t');
    }

    fn parse_key(&mut self) -> PResult<String> {
        if !self.check(|b| b.is_ascii_lowercase() || b == b'*') {
            return Err(ParseError);
        }
        let bytes = self.scan_while(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.' | b'*')
        });
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn parse_parameters(&mut self) -> PResult<Parameters> {
        let mut output = Parameters::new();
        while !self.eos() {
            if !self.scan_byte(b';') {
                break;
            }
            self.consume_sp();
            let key = self.parse_key()?;
            let value = if self.scan_byte(b'=') {
                self.parse_bare_item()?
            } else {
                Value::Boolean(true)
            };
            output.insert(key, value);
        }
        Ok(output)
    }

    fn parse_bare_item(&mut self) -> PResult<Value> {
        match self.peek() {
            Some(b) if b == b'-' || b.is_ascii_digit() => self.parse_integer_or_decimal(),
            Some(b'"') => self.parse_string(),
            Some(b) if b.is_ascii_alphabetic() || b == b'*' => self.parse_token(),
            Some(b':') => self.parse_byte_sequence(),
            Some(b'?') => self.parse_boolean(),
            _ => Err(ParseError),
        }
    }

    fn parse_integer_or_decimal(&mut self) -> PResult<Value> {
        let start = self.pos;
        self.scan_byte(b'-');
        let int_part = self.scan_while(|b| b.is_ascii_digit());
        if int_part.is_empty() {
            self.pos = start;
            return Err(ParseError);
        }
        let int_len = int_part.len();

        let mut frac_len = 0usize;
        if self.peek() == Some(b'.') {
            let dot = self.pos;
            self.pos += 1;
            let digits = self.scan_while(|b| b.is_ascii_digit());
            if digits.is_empty() {
                self.pos = dot;
            } else {
                frac_len = 1 + digits.len();
            }
        }

        let text = std::str::from_utf8(&self.input[start..self.pos]).map_err(|_| ParseError)?;
        if frac_len > 0 {
            if int_len > 12 || frac_len > 4 {
                return Err(ParseError);
            }
            Ok(Value::Decimal(crate::vendor::ruby_coerce::to_f(text)))
        } else {
            if int_len > 15 {
                return Err(ParseError);
            }
            Ok(Value::Integer(crate::vendor::ruby_coerce::to_i(text)))
        }
    }

    fn parse_string(&mut self) -> PResult<Value> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        loop {
            match self.peek() {
                Some(b'\\') => match self.input.get(self.pos + 1).copied() {
                    Some(c @ (b'\\' | b'"')) => {
                        self.pos += 2;
                        out.push(c as char);
                    }
                    _ => break,
                },
                Some(b)
                    if (0x20..=0x21).contains(&b)
                        || (0x23..=0x5b).contains(&b)
                        || (0x5d..=0x7e).contains(&b) =>
                {
                    self.pos += 1;
                    out.push(b as char);
                }
                _ => break,
            }
        }
        self.expect_byte(b'"')?;
        Ok(Value::String(out))
    }

    fn parse_token(&mut self) -> PResult<Value> {
        let bytes = self.scan_while(|b| is_token_char(b as char));
        Ok(Value::Token(String::from_utf8_lossy(bytes).into_owned()))
    }

    fn parse_byte_sequence(&mut self) -> PResult<Value> {
        self.expect_byte(b':')?;
        let bytes =
            self.scan_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
        let encoded = String::from_utf8_lossy(bytes).into_owned();
        self.expect_byte(b':')?;
        Ok(Value::ByteSequence(crate::vendor::base64::decode64(
            &encoded,
        )))
    }

    fn parse_boolean(&mut self) -> PResult<Value> {
        if self.peek() != Some(b'?') {
            return Err(ParseError);
        }
        match self.input.get(self.pos + 1).copied() {
            Some(b @ (b'0' | b'1')) => {
                self.pos += 2;
                Ok(Value::Boolean(b == b'1'))
            }
            _ => Err(ParseError),
        }
    }

    fn parse_item(&mut self) -> PResult<Item> {
        let value = self.parse_bare_item()?;
        let parameters = self.parse_parameters()?;
        Ok(Item { value, parameters })
    }

    fn parse_item_or_inner_list(&mut self) -> PResult<Member> {
        if self.peek() == Some(b'(') {
            self.parse_inner_list().map(Member::InnerList)
        } else {
            self.parse_item().map(Member::Item)
        }
    }

    fn parse_inner_list(&mut self) -> PResult<InnerList> {
        let mut output = Vec::new();
        self.expect_byte(b'(')?;
        while !self.eos() {
            self.consume_sp();
            if self.scan_byte(b')') {
                let parameters = self.parse_parameters()?;
                return Ok(InnerList {
                    value: output,
                    parameters,
                });
            }
            output.push(self.parse_item()?);
            if !self.check(|b| b == b' ' || b == b')') {
                return Err(ParseError);
            }
        }
        Err(ParseError)
    }

    fn parse_list(&mut self) -> PResult<Vec<Member>> {
        let mut output = Vec::new();
        while !self.eos() {
            output.push(self.parse_item_or_inner_list()?);
            self.consume_ows();
            if self.eos() {
                return Ok(output);
            }
            self.expect_byte(b',')?;
            self.consume_ows();
            if self.eos() {
                return Err(ParseError);
            }
        }
        Ok(output)
    }

    fn parse_dictionary(&mut self) -> PResult<Dictionary> {
        let mut output = Dictionary::new();
        while !self.eos() {
            let key = self.parse_key()?;
            let value = if self.scan_byte(b'=') {
                self.parse_item_or_inner_list()?
            } else {
                let parameters = self.parse_parameters()?;
                Member::Item(Item {
                    value: Value::Boolean(true),
                    parameters,
                })
            };
            output.insert(key, value);
            self.consume_ows();
            if self.eos() {
                return Ok(output);
            }
            self.expect_byte(b',')?;
            self.consume_ows();
            if self.eos() {
                return Err(ParseError);
            }
        }
        Ok(output)
    }
}

fn ensure_ascii_only(input: &str) -> PResult<()> {
    if input.is_ascii() {
        Ok(())
    } else {
        Err(ParseError)
    }
}

fn parse_with<T>(input: &str, f: impl FnOnce(&mut Parser<'_>) -> PResult<T>) -> PResult<T> {
    ensure_ascii_only(input)?;
    let mut parser = Parser::new(input);
    parser.consume_sp();
    let output = f(&mut parser)?;
    parser.consume_sp();
    if !parser.eos() {
        return Err(ParseError);
    }
    Ok(output)
}

pub fn parse_list(input: &str) -> PResult<Vec<Member>> {
    parse_with(input, |p| p.parse_list())
}

pub fn parse_dictionary(input: &str) -> PResult<Dictionary> {
    parse_with(input, |p| p.parse_dictionary())
}

pub fn parse_item(input: &str) -> PResult<Item> {
    parse_with(input, |p| p.parse_item())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_signature_input_dictionary() {
        let d =
            parse_dictionary(r#"sig1=("@method" "@target-uri");created=1618884473;keyid="test""#)
                .unwrap();
        let Member::InnerList(list) = &d["sig1"] else {
            panic!("expected an inner list");
        };
        assert_eq!(list.value.len(), 2);
        assert_eq!(list.value[0].value, Value::String("@method".into()));
        assert_eq!(
            list.parameters.get("created"),
            Some(&Value::Integer(1618884473))
        );
        assert_eq!(
            list.parameters.get("keyid"),
            Some(&Value::String("test".into()))
        );
    }

    #[test]
    fn duplicate_keys_keep_the_first_position_and_the_last_value() {
        let d = parse_dictionary("a=1, b=2, a=3").unwrap();
        let keys: Vec<&str> = d.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["a", "b"]);
        assert_eq!(d["a"], Member::Item(Item::bare(Value::Integer(3))));
    }

    #[test]
    fn decimal_limits_come_from_the_capture_lengths() {
        assert_eq!(
            parse_item("1.123").unwrap().value,
            Value::Decimal(1.123_f64)
        );
        assert_eq!(parse_item("1.1234"), Err(ParseError));
        assert_eq!(parse_item("1234567890123.1"), Err(ParseError));
        assert_eq!(
            parse_item("999999999999999").unwrap().value,
            Value::Integer(999_999_999_999_999)
        );
        assert_eq!(parse_item("1000000000000000"), Err(ParseError));
    }

    #[test]
    fn byte_sequences_use_the_permissive_decoder() {
        assert_eq!(
            parse_item(":YWJj:").unwrap().value,
            Value::ByteSequence(b"abc".to_vec())
        );
        assert_eq!(parse_item("::").unwrap().value, Value::ByteSequence(vec![]));
    }

    #[test]
    fn a_valueless_dictionary_member_is_item_true() {
        let d = parse_dictionary("a;x=1").unwrap();
        let Member::Item(item) = &d["a"] else {
            panic!("expected an item")
        };
        assert_eq!(item.value, Value::Boolean(true));
        assert_eq!(item.parameters["x"], Value::Integer(1));
    }

    #[test]
    fn serializes_the_signature_params_line_shape() {
        let list = InnerList {
            value: vec![
                Item::bare(Value::String("@method".into())),
                Item::bare(Value::String("@target-uri".into())),
            ],
            parameters: {
                let mut p = Parameters::new();
                p.insert("created".into(), Value::Integer(1618884473));
                p.insert("keyid".into(), Value::String("test".into()));
                p
            },
        };
        assert_eq!(
            serialize(&Input::List(vec![Member::InnerList(list)]))
                .unwrap()
                .unwrap(),
            r#"("@method" "@target-uri");created=1618884473;keyid="test""#
        );
    }

    #[test]
    fn empty_dictionary_and_list_serialize_to_nil() {
        assert_eq!(serialize(&Input::Dictionary(Dictionary::new())), Ok(None));
        assert_eq!(serialize(&Input::List(vec![])), Ok(None));
    }

    #[test]
    fn strings_must_be_ascii_printable_and_escape_quotes() {
        assert_eq!(
            serialize_bare_item(&Value::String(r#"a"b\c"#.into())).unwrap(),
            r#""a\"b\\c""#
        );
        assert_eq!(
            serialize_bare_item(&Value::String("tab\t".into())),
            Err(SerializeError)
        );
    }

    #[test]
    fn non_ascii_input_is_a_parse_error() {
        assert_eq!(parse_dictionary("a=\"é\""), Err(ParseError));
    }

    #[test]
    fn round_half_even_matches_ruby_on_exact_ties() {
        assert_eq!(round_half_even_3(0.0625), 0.062);
        assert_eq!(round_half_even_3(0.0635), 0.064);
        assert_eq!(ruby_float_to_s(round_half_even_3(1.0)), "1.0");
        assert_eq!(ruby_float_to_s(round_half_even_3(-0.0)), "-0.0");
    }
}
