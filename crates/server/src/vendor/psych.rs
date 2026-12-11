use std::ffi::{c_void, CStr, CString};
use std::mem::MaybeUninit;
use std::ptr;
use std::sync::OnceLock;

use regex::Regex;
use unsafe_libyaml_norway as unsafe_sys;

use crate::vendor::base64;
use crate::vendor::posix;
use crate::vendor::ruby_coerce;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(String),
    Float(f64),
    Str(String),
    Symbol(String),
    Array(Vec<Value>),
    Hash(Vec<(Value, Value)>),
    IndifferentHash(Vec<(Value, Value)>),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(value) => value.parse().ok(),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn entries(&self) -> Option<&Vec<(Value, Value)>> {
        match self {
            Value::Hash(entries) | Value::IndifferentHash(entries) => Some(entries),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries()?
            .iter()
            .find(|(name, _)| name.as_str() == Some(key))
            .map(|(_, value)| value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Syntax {
        line: u64,
        column: u64,
        problem: String,
        context: Option<String>,
    },
    DisallowedClass(String),
    AliasesNotEnabled,
    AnchorNotDefined(String),
    Unsupported(String),
    Emit(String),
}

impl Error {
    pub fn ruby_class(&self) -> &'static str {
        match self {
            Error::Syntax { .. } => "Psych::SyntaxError",
            Error::DisallowedClass(_) => "Psych::DisallowedClass",
            Error::AliasesNotEnabled => "Psych::AliasesNotEnabled",
            Error::AnchorNotDefined(_) => "Psych::AnchorNotDefined",
            Error::Unsupported(_) => "Psych::Exception",
            Error::Emit(_) => "RuntimeError",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Error::Syntax {
                line,
                column,
                problem,
                context,
            } => {
                let mut described = problem.clone();
                if let Some(context) = context {
                    described.push(' ');
                    described.push_str(context);
                }
                format!("(<unknown>): {described} at line {line} column {column}")
            }
            Error::DisallowedClass(name) => format!("Tried to load unspecified class: {name}"),
            Error::AliasesNotEnabled => "Alias parsing was not enabled. To enable it, pass `aliases: true` to `Psych::load` or `Psych::safe_load`.".to_owned(),
            Error::AnchorNotDefined(anchor) => {
                format!("An alias referenced an unknown anchor: {anchor}")
            }
            Error::Unsupported(what) => format!("Unsupported by this port: {what}"),
            Error::Emit(problem) => problem.clone(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.ruby_class(), self.message())
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

const TAG_NULL: &str = "tag:yaml.org,2002:null";
const TAG_STR: &str = "tag:yaml.org,2002:str";
const TAG_BINARY: &str = "tag:yaml.org,2002:binary";
const TAG_FLOAT: &str = "tag:yaml.org,2002:float";
const TAG_SET: &str = "tag:yaml.org,2002:set";
const TAG_OMAP: &str = "tag:yaml.org,2002:omap";
const TAG_HWIA: &str = "!ruby/hash:ActiveSupport::HashWithIndifferentAccess";
const CLASS_HWIA: &str = "ActiveSupport::HashWithIndifferentAccess";

pub fn dump(value: &Value) -> Result<String> {
    let mut emitter = Emitter::new()?;
    emitter.stream_start()?;
    emitter.document_start()?;
    emitter.value(value)?;
    emitter.document_end()?;
    emitter.stream_end()?;
    let substitutions = std::mem::take(&mut emitter.substitutions);
    let mut out = emitter.finish()?;
    for (placeholder, escape) in substitutions {
        out = out.replace(&placeholder, &escape);
    }
    Ok(out)
}

const PLACEHOLDER_DELIMITERS: [(char, char); 7] = [
    ('<', '>'),
    ('{', '}'),
    ('[', ']'),
    ('(', ')'),
    ('|', '|'),
    ('~', '~'),
    ('^', '^'),
];

type Substitutions = Vec<(String, String)>;

fn astral_substitution(text: &str) -> Option<Result<(String, Substitutions)>> {
    if !text.chars().any(|character| character as u32 > 0xFFFF) {
        return None;
    }
    let Some((open, close)) = PLACEHOLDER_DELIMITERS
        .iter()
        .copied()
        .find(|(open, close)| {
            let candidate = format!("{open}{}{close}", "0".repeat(8));
            !text.contains(*open) && !text.contains(*close) && !text.contains(&candidate)
        })
    else {
        return Some(Err(Error::Emit(
            "no astral placeholder is free of the scalar".to_owned(),
        )));
    };
    let mut substitutions = Vec::new();
    let mut rewritten = String::with_capacity(text.len());
    for character in text.chars() {
        let code = character as u32;
        if code > 0xFFFF {
            let placeholder = format!("{open}{:08}{close}", substitutions.len());
            rewritten.push_str(&placeholder);
            substitutions.push((placeholder, format!("\\U{code:08X}")));
        } else {
            rewritten.push(character);
        }
    }
    Some(Ok((rewritten, substitutions)))
}

pub fn safe_load(
    input: &str,
    permitted_classes: &[&str],
    permitted_symbols: &[&str],
    aliases: bool,
) -> Result<Option<Value>> {
    let Some(root) = parse_first_document(input)? else {
        return Ok(None);
    };
    let loader = Loader {
        permitted_classes,
        permitted_symbols,
        aliases,
    };
    let mut anchors: Vec<(String, Value)> = Vec::new();
    loader.accept(&root, &mut anchors).map(Some)
}

struct Emitter {
    emitter: Box<MaybeUninit<unsafe_sys::yaml_emitter_t>>,
    out: Box<Output>,
    substitutions: Substitutions,
}

struct Output(Vec<u8>);

unsafe fn write_handler(data: *mut c_void, buffer: *mut u8, size: u64) -> i32 {
    let out = &mut *(data as *mut Output);
    out.0
        .extend_from_slice(std::slice::from_raw_parts(buffer, size as usize));
    1
}

macro_rules! init_event {
    ($call:expr, $what:literal) => {
        if $call.fail {
            return Err(Error::Emit($what.to_owned()));
        }
    };
}

impl Emitter {
    fn new() -> Result<Self> {
        let mut emitter = Box::new(MaybeUninit::<unsafe_sys::yaml_emitter_t>::uninit());
        let mut out = Box::new(Output(Vec::new()));
        unsafe {
            if unsafe_sys::yaml_emitter_initialize(emitter.as_mut_ptr()).fail {
                return Err(Error::Emit("could not initialize the emitter".to_owned()));
            }
            unsafe_sys::yaml_emitter_set_unicode(emitter.as_mut_ptr(), true);
            unsafe_sys::yaml_emitter_set_output(
                emitter.as_mut_ptr(),
                write_handler,
                out.as_mut() as *mut Output as *mut c_void,
            );
        }
        Ok(Emitter {
            emitter,
            out,
            substitutions: Vec::new(),
        })
    }

    fn emit(&mut self, event: *mut unsafe_sys::yaml_event_t) -> Result<()> {
        unsafe {
            if unsafe_sys::yaml_emitter_emit(self.emitter.as_mut_ptr(), event).fail {
                let emitter: &unsafe_sys::yaml_emitter_t = &*self.emitter.as_ptr();
                let problem = emitter.problem;
                let problem = if problem.is_null() {
                    "emitter error".to_owned()
                } else {
                    CStr::from_ptr(problem.cast())
                        .to_string_lossy()
                        .into_owned()
                };
                return Err(Error::Emit(problem));
            }
        }
        Ok(())
    }

    fn stream_start(&mut self) -> Result<()> {
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_stream_start_event_initialize(
                    event.as_mut_ptr(),
                    unsafe_sys::YAML_UTF8_ENCODING
                ),
                "stream start"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn stream_end(&mut self) -> Result<()> {
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_stream_end_event_initialize(event.as_mut_ptr()),
                "stream end"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn document_start(&mut self) -> Result<()> {
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_document_start_event_initialize(
                    event.as_mut_ptr(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    false,
                ),
                "document start"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn document_end(&mut self) -> Result<()> {
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_document_end_event_initialize(event.as_mut_ptr(), true),
                "document end"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn scalar(
        &mut self,
        value: &str,
        tag: Option<&str>,
        plain_implicit: bool,
        quoted_implicit: bool,
        style: unsafe_sys::yaml_scalar_style_t,
    ) -> Result<()> {
        let tag = tag.map(|tag| CString::new(tag).expect("a Psych tag has no interior NUL"));
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_scalar_event_initialize(
                    event.as_mut_ptr(),
                    ptr::null(),
                    tag.as_ref()
                        .map_or(ptr::null(), |tag| tag.as_ptr() as *const u8),
                    value.as_ptr(),
                    value.len() as i32,
                    plain_implicit,
                    quoted_implicit,
                    style,
                ),
                "scalar"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn sequence_start(&mut self, tag: Option<&str>, implicit: bool) -> Result<()> {
        let tag = tag.map(|tag| CString::new(tag).expect("a Psych tag has no interior NUL"));
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_sequence_start_event_initialize(
                    event.as_mut_ptr(),
                    ptr::null(),
                    tag.as_ref()
                        .map_or(ptr::null(), |tag| tag.as_ptr() as *const u8),
                    implicit,
                    unsafe_sys::YAML_BLOCK_SEQUENCE_STYLE,
                ),
                "sequence start"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn sequence_end(&mut self) -> Result<()> {
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_sequence_end_event_initialize(event.as_mut_ptr()),
                "sequence end"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn mapping_start(&mut self, tag: Option<&str>, implicit: bool) -> Result<()> {
        let tag = tag.map(|tag| CString::new(tag).expect("a Psych tag has no interior NUL"));
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_mapping_start_event_initialize(
                    event.as_mut_ptr(),
                    ptr::null(),
                    tag.as_ref()
                        .map_or(ptr::null(), |tag| tag.as_ptr() as *const u8),
                    implicit,
                    unsafe_sys::YAML_BLOCK_MAPPING_STYLE,
                ),
                "mapping start"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn mapping_end(&mut self) -> Result<()> {
        unsafe {
            let mut event = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            init_event!(
                unsafe_sys::yaml_mapping_end_event_initialize(event.as_mut_ptr()),
                "mapping end"
            );
            self.emit(event.as_mut_ptr())
        }
    }

    fn value(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::Null => self.scalar(
                "",
                Some(TAG_NULL),
                true,
                false,
                unsafe_sys::YAML_ANY_SCALAR_STYLE,
            ),
            Value::Bool(flag) => self.scalar(
                if *flag { "true" } else { "false" },
                None,
                true,
                false,
                unsafe_sys::YAML_ANY_SCALAR_STYLE,
            ),
            Value::Int(digits) => {
                self.scalar(digits, None, true, false, unsafe_sys::YAML_ANY_SCALAR_STYLE)
            }
            Value::Float(number) => {
                let rendered = if number.is_nan() {
                    ".nan".to_owned()
                } else if number.is_infinite() {
                    if number.is_sign_positive() {
                        ".inf".to_owned()
                    } else {
                        "-.inf".to_owned()
                    }
                } else {
                    ruby_float_to_s(*number)
                };
                self.scalar(
                    &rendered,
                    None,
                    true,
                    false,
                    unsafe_sys::YAML_ANY_SCALAR_STYLE,
                )
            }
            Value::Symbol(name) => {
                if name.is_empty() {
                    self.scalar(
                        "",
                        Some("!ruby/symbol"),
                        false,
                        false,
                        unsafe_sys::YAML_ANY_SCALAR_STYLE,
                    )
                } else {
                    self.scalar(
                        &format!(":{name}"),
                        None,
                        true,
                        false,
                        unsafe_sys::YAML_ANY_SCALAR_STYLE,
                    )
                }
            }
            Value::Str(text) => {
                let node = string_node(text);
                match astral_substitution(text) {
                    None => self.scalar(text, node.tag, node.plain, node.quote, node.style),
                    Some(Err(error)) => Err(error),
                    Some(Ok((rewritten, substitutions))) => {
                        self.substitutions.extend(substitutions);
                        self.scalar(
                            &rewritten,
                            node.tag,
                            node.plain,
                            node.quote,
                            unsafe_sys::YAML_DOUBLE_QUOTED_SCALAR_STYLE,
                        )
                    }
                }
            }
            Value::Array(items) => {
                self.sequence_start(None, true)?;
                for item in items {
                    self.value(item)?;
                }
                self.sequence_end()
            }
            Value::Hash(entries) => {
                self.mapping_start(None, true)?;
                for (key, entry) in entries {
                    self.value(key)?;
                    self.value(entry)?;
                }
                self.mapping_end()
            }
            Value::IndifferentHash(entries) => {
                self.mapping_start(Some(TAG_HWIA), false)?;
                for (key, entry) in entries {
                    self.value(key)?;
                    self.value(entry)?;
                }
                self.mapping_end()
            }
        }
    }

    fn finish(mut self) -> Result<String> {
        unsafe {
            if unsafe_sys::yaml_emitter_flush(self.emitter.as_mut_ptr()).fail {
                return Err(Error::Emit("flush".to_owned()));
            }
        }
        String::from_utf8(self.out.as_ref().0.clone())
            .map_err(|_| Error::Emit("the emitter produced invalid UTF-8".to_owned()))
    }
}

impl Drop for Emitter {
    fn drop(&mut self) {
        unsafe { unsafe_sys::yaml_emitter_delete(self.emitter.as_mut_ptr()) };
    }
}

struct StringNode {
    tag: Option<&'static str>,
    plain: bool,
    quote: bool,
    style: unsafe_sys::yaml_scalar_style_t,
}

fn newline_before_end(text: &str) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();
    bytes.iter().enumerate().any(|(index, byte)| {
        if *byte != b'\n' {
            return false;
        }
        let after = index + 1;
        !(after == len || (after + 1 == len && bytes[len - 1] == b'\n'))
    })
}

fn non_word_start_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!("(?m)^[^{}][^\"]*$", posix::word_class()))
            .expect("the non-word-start pattern is valid")
    })
}

fn octal_with_invalid_digit_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^0[0-7]*[89]").expect("the octal pattern is valid"))
}

fn string_node(text: &str) -> StringNode {
    let plain_node = |style| StringNode {
        tag: None,
        plain: true,
        quote: true,
        style,
    };
    if newline_before_end(text) {
        return plain_node(unsafe_sys::YAML_LITERAL_SCALAR_STYLE);
    }
    if text == "<<" {
        return StringNode {
            tag: Some(TAG_STR),
            plain: false,
            quote: false,
            style: unsafe_sys::YAML_SINGLE_QUOTED_SCALAR_STYLE,
        };
    }
    if matches!(text, "y" | "Y" | "n" | "N") {
        return plain_node(unsafe_sys::YAML_DOUBLE_QUOTED_SCALAR_STYLE);
    }
    if non_word_start_regex().is_match(text) {
        return plain_node(unsafe_sys::YAML_DOUBLE_QUOTED_SCALAR_STYLE);
    }
    let tokenized = scalar_scanner::tokenize(text);
    let is_string = matches!(tokenized, scalar_scanner::Token::Value(Value::Str(_)));
    if !is_string || octal_with_invalid_digit_regex().is_match(text) {
        return plain_node(unsafe_sys::YAML_SINGLE_QUOTED_SCALAR_STYLE);
    }
    plain_node(unsafe_sys::YAML_PLAIN_SCALAR_STYLE)
}

pub fn ruby_float_to_s(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number.is_infinite() {
        return if number.is_sign_positive() {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        };
    }
    let exponential = format!("{number:e}");
    let (mantissa, exponent) = exponential
        .split_once('e')
        .expect("Rust's exponential form always carries an exponent");
    let exponent: i32 = exponent.parse().expect("the exponent parses");
    let negative = mantissa.starts_with('-');
    let mantissa = mantissa.trim_start_matches('-');
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let trimmed = digits.trim_end_matches('0');
    let digits = if trimmed.is_empty() { "0" } else { trimmed };
    let decimal_point = exponent + 1;

    let sign = if negative { "-" } else { "" };
    let body = if digits == "0" {
        "0.0".to_owned()
    } else if decimal_point > 0 && decimal_point <= 15 {
        let point = decimal_point as usize;
        if point >= digits.len() {
            format!("{}{}.0", digits, "0".repeat(point - digits.len()))
        } else {
            format!("{}.{}", &digits[..point], &digits[point..])
        }
    } else if decimal_point <= 0 && decimal_point > -4 {
        format!("0.{}{}", "0".repeat((-decimal_point) as usize), digits)
    } else {
        let fraction = if digits.len() > 1 { &digits[1..] } else { "0" };
        let power = decimal_point - 1;
        format!(
            "{}.{}e{}{:02}",
            &digits[..1],
            fraction,
            if power < 0 { '-' } else { '+' },
            power.abs()
        )
    };
    format!("{sign}{body}")
}

pub mod scalar_scanner {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Token {
        Value(Value),
        Date,
        Time,
    }

    macro_rules! pattern {
        ($name:ident, $source:expr) => {
            fn $name() -> &'static Regex {
                static RE: OnceLock<Regex> = OnceLock::new();
                RE.get_or_init(|| Regex::new($source).expect("the scanner pattern is valid"))
            }
        };
    }

    pattern!(
        time_regex,
        r"(?m)^-?[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}(?:[Tt]|[ \t\r\n\x0b\x0c]+)[0-9]{1,2}:[0-9][0-9]:[0-9][0-9](?:\.[0-9]*)?(?:[ \t\r\n\x0b\x0c]*(?:Z|[-+][0-9]{1,2}:?(?:[0-9][0-9])?))?$"
    );
    pattern!(
        date_regex,
        r"(?m)^[0-9]{4}-(?:1[012]|0[0-9]|[0-9])-(?:[12][0-9]|3[01]|0[0-9]|[0-9])$"
    );
    pattern!(
        float_regex,
        r"(?m)^(?:[-+]?(?:[0-9][0-9_,]*)?\.[0-9]*(?:[eE][-+][0-9]+)?)$"
    );
    pattern!(
        integer_legacy_regex,
        r"(?m)^(?:[-+]?0b[_,]*[0-1][0-1_,]*|[-+]?0[_,]*[0-7][0-7_,]*|[-+]?(?:0|[1-9](?:[0-9]|,[0-9]|_[0-9])*)|[-+]?0x[_,]*[0-9a-fA-F][0-9a-fA-F_,]*)$"
    );
    pattern!(
        sexagesimal_int_regex,
        r"(?m)^[-+]?[0-9][0-9_]*(?::[0-5]?[0-9]){1,2}$"
    );
    pattern!(
        sexagesimal_float_regex,
        r"(?m)^[-+]?[0-9][0-9_]*(?::[0-5]?[0-9]){1,2}\.[0-9_]*$"
    );
    pattern!(not_boolish_regex, r"(?mi)^[^ytonf~]");
    pattern!(null_word_regex, r"(?mi)^null$");
    pattern!(true_word_regex, r"(?mi)^(yes|true|on)$");
    pattern!(false_word_regex, r"(?mi)^(no|false|off)$");
    pattern!(positive_infinity_regex, r"(?mi)^\+?\.inf$");
    pattern!(negative_infinity_regex, r"(?mi)^-\.inf$");
    pattern!(nan_regex, r"(?mi)^\.nan$");
    pattern!(lone_point_regex, r"(?m)\A[-+]?\.\z");

    fn alpha_ish_regex() -> &'static Regex {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| {
            Regex::new(&format!(
                r"(?m)^[^0-9.:\-]?[{}_ \t\r\n\x0b\x0c!@#$%\^&*(){{}}<>|/\\~;=]+",
                posix::alpha_class()
            ))
            .expect("the alpha pattern is valid")
        })
    }

    pub fn tokenize(text: &str) -> Token {
        if text.is_empty() {
            return Token::Value(Value::Null);
        }

        if alpha_ish_regex().is_match(text) || text.contains('\n') {
            if text.chars().count() > 5 {
                return Token::Value(Value::Str(text.to_owned()));
            }
            if not_boolish_regex().is_match(text) {
                return Token::Value(Value::Str(text.to_owned()));
            }
            if text == "~" || null_word_regex().is_match(text) {
                return Token::Value(Value::Null);
            }
            if true_word_regex().is_match(text) {
                return Token::Value(Value::Bool(true));
            }
            if false_word_regex().is_match(text) {
                return Token::Value(Value::Bool(false));
            }
            return Token::Value(Value::Str(text.to_owned()));
        }

        if time_regex().is_match(text) {
            return Token::Time;
        }

        if date_regex().is_match(text) {
            return Token::Date;
        }

        if positive_infinity_regex().is_match(text) {
            return Token::Value(Value::Float(f64::INFINITY));
        }
        if negative_infinity_regex().is_match(text) {
            return Token::Value(Value::Float(f64::NEG_INFINITY));
        }
        if nan_regex().is_match(text) {
            return Token::Value(Value::Float(f64::NAN));
        }

        if let Some(symbol) = symbol_body(text) {
            return Token::Value(Value::Symbol(symbol));
        }

        if sexagesimal_int_regex().is_match(text) {
            let mut total: i128 = 0;
            for (index, part) in text.split(':').enumerate() {
                let power = (index as i32 - 2).unsigned_abs();
                total += ruby_coerce::to_i(part) as i128 * 60_i128.pow(power);
            }
            return Token::Value(Value::Int(total.to_string()));
        }

        if sexagesimal_float_regex().is_match(text) {
            let mut total: f64 = 0.0;
            for (index, part) in text.split(':').enumerate() {
                let power = index as i32 - 2;
                total += ruby_coerce::to_f(part) * 60_f64.powi(power.abs());
            }
            return Token::Value(Value::Float(total));
        }

        if float_regex().is_match(text) {
            if lone_point_regex().is_match(text) {
                return Token::Value(Value::Str(text.to_owned()));
            }
            let cleaned: String = text.chars().filter(|c| *c != ',' && *c != '_').collect();
            let cleaned = strip_point_before_exponent(&cleaned);
            return match cleaned.parse::<f64>() {
                Ok(number) => Token::Value(Value::Float(number)),
                Err(_) => Token::Value(Value::Str(text.to_owned())),
            };
        }

        if integer_legacy_regex().is_match(text) {
            let cleaned: String = text.chars().filter(|c| *c != ',' && *c != '_').collect();
            if let Some(digits) = ruby_integer(&cleaned) {
                return Token::Value(Value::Int(digits));
            }
        }

        Token::Value(Value::Str(text.to_owned()))
    }

    fn strip_point_before_exponent(text: &str) -> String {
        if let Some(index) = text.find(".e").or_else(|| text.find(".E")) {
            let mut out = text.to_owned();
            out.remove(index);
            return out;
        }
        match text.strip_suffix('.') {
            Some(stripped) => stripped.to_owned(),
            None => text.to_owned(),
        }
    }

    fn symbol_body(text: &str) -> Option<String> {
        let rest = text.strip_prefix(':')?;
        let first = rest.chars().next()?;
        if first == '\n' {
            return None;
        }
        if first == '"' || first == '\'' {
            let line = rest.split('\n').next().unwrap_or(rest);
            if let Some(close) = line.rfind(first) {
                if close > 0 {
                    let inner = &line[first.len_utf8()..close];
                    return Some(inner.strip_prefix(':').unwrap_or(inner).to_owned());
                }
            }
        }
        Some(rest.to_owned())
    }

    pub fn ruby_integer(text: &str) -> Option<String> {
        let (negative, body) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let lower = body.to_ascii_lowercase();
        let (radix, digits) = if let Some(rest) = lower.strip_prefix("0x") {
            (16u32, rest)
        } else if let Some(rest) = lower.strip_prefix("0b") {
            (2u32, rest)
        } else if let Some(rest) = lower.strip_prefix("0o") {
            (8u32, rest)
        } else if lower.len() > 1 && lower.starts_with('0') {
            (8u32, &lower[1..])
        } else {
            (10u32, lower.as_str())
        };
        if digits.is_empty() {
            return None;
        }
        let mut decimal: Vec<u8> = vec![0];
        for character in digits.chars() {
            let digit = character.to_digit(radix)?;
            let mut carry = digit;
            for slot in decimal.iter_mut() {
                let product = u32::from(*slot) * radix + carry;
                *slot = (product % 10) as u8;
                carry = product / 10;
            }
            while carry > 0 {
                decimal.push((carry % 10) as u8);
                carry /= 10;
            }
        }
        while decimal.len() > 1 && *decimal.last().expect("the buffer is never empty") == 0 {
            decimal.pop();
        }
        let rendered: String = decimal
            .iter()
            .rev()
            .map(|digit| char::from(b'0' + digit))
            .collect();
        if rendered == "0" || !negative {
            return Some(rendered);
        }
        Some(format!("-{rendered}"))
    }
}

#[derive(Clone, Debug)]
enum Node {
    Scalar {
        value: String,
        anchor: Option<String>,
        tag: Option<String>,
        quoted: bool,
    },
    Sequence {
        anchor: Option<String>,
        tag: Option<String>,
        children: Vec<Node>,
    },
    Mapping {
        anchor: Option<String>,
        tag: Option<String>,
        children: Vec<Node>,
    },
    Alias(String),
}

impl Node {
    fn anchor(&self) -> Option<&str> {
        match self {
            Node::Scalar { anchor, .. }
            | Node::Sequence { anchor, .. }
            | Node::Mapping { anchor, .. } => anchor.as_deref(),
            Node::Alias(_) => None,
        }
    }

    fn tag(&self) -> Option<&str> {
        match self {
            Node::Scalar { tag, .. } | Node::Sequence { tag, .. } | Node::Mapping { tag, .. } => {
                tag.as_deref()
            }
            Node::Alias(_) => None,
        }
    }
}

struct Parser {
    parser: Box<MaybeUninit<unsafe_sys::yaml_parser_t>>,
    input: Vec<u8>,
}

impl Parser {
    fn new(input: &str) -> Result<Self> {
        let bytes = input.as_bytes().to_vec();
        let mut parser = Box::new(MaybeUninit::<unsafe_sys::yaml_parser_t>::uninit());
        unsafe {
            if unsafe_sys::yaml_parser_initialize(parser.as_mut_ptr()).fail {
                return Err(Error::Emit("could not initialize the parser".to_owned()));
            }
            unsafe_sys::yaml_parser_set_input_string(
                parser.as_mut_ptr(),
                bytes.as_ptr(),
                bytes.len() as u64,
            );
        }
        Ok(Parser {
            parser,
            input: bytes,
        })
    }

    fn error(&self) -> Error {
        unsafe {
            let parser = &*self.parser.as_ptr();
            let problem = if parser.problem.is_null() {
                "unknown problem".to_owned()
            } else {
                CStr::from_ptr(parser.problem.cast())
                    .to_string_lossy()
                    .into_owned()
            };
            let context = if parser.context.is_null() {
                None
            } else {
                Some(
                    CStr::from_ptr(parser.context.cast())
                        .to_string_lossy()
                        .into_owned(),
                )
            };
            Error::Syntax {
                line: parser.context_mark.line + 1,
                column: parser.context_mark.column + 1,
                problem,
                context,
            }
        }
    }

    fn next_event(&mut self) -> Result<Event> {
        unsafe {
            let mut raw = MaybeUninit::<unsafe_sys::yaml_event_t>::uninit();
            if unsafe_sys::yaml_parser_parse(self.parser.as_mut_ptr(), raw.as_mut_ptr()).fail {
                return Err(self.error());
            }
            let mut raw = raw.assume_init();
            let event = Event::from_raw(&raw);
            unsafe_sys::yaml_event_delete(&mut raw);
            Ok(event)
        }
    }
}

impl Drop for Parser {
    fn drop(&mut self) {
        unsafe { unsafe_sys::yaml_parser_delete(self.parser.as_mut_ptr()) };
        self.input.clear();
    }
}

enum Event {
    StreamStart,
    StreamEnd,
    DocumentStart,
    DocumentEnd,
    Alias(String),
    Scalar {
        value: String,
        anchor: Option<String>,
        tag: Option<String>,
        quoted: bool,
    },
    SequenceStart {
        anchor: Option<String>,
        tag: Option<String>,
    },
    SequenceEnd,
    MappingStart {
        anchor: Option<String>,
        tag: Option<String>,
    },
    MappingEnd,
    Other,
}

unsafe fn optional_string(pointer: *const u8) -> Option<String> {
    if pointer.is_null() {
        None
    } else {
        Some(
            CStr::from_ptr(pointer as *const std::os::raw::c_char)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

impl Event {
    unsafe fn from_raw(event: &unsafe_sys::yaml_event_t) -> Event {
        match event.type_ {
            unsafe_sys::YAML_STREAM_START_EVENT => Event::StreamStart,
            unsafe_sys::YAML_STREAM_END_EVENT => Event::StreamEnd,
            unsafe_sys::YAML_DOCUMENT_START_EVENT => Event::DocumentStart,
            unsafe_sys::YAML_DOCUMENT_END_EVENT => Event::DocumentEnd,
            unsafe_sys::YAML_ALIAS_EVENT => {
                Event::Alias(optional_string(event.data.alias.anchor).unwrap_or_default())
            }
            unsafe_sys::YAML_SCALAR_EVENT => {
                let scalar = event.data.scalar;
                let value = std::slice::from_raw_parts(scalar.value, scalar.length as usize);
                Event::Scalar {
                    value: String::from_utf8_lossy(value).into_owned(),
                    anchor: optional_string(scalar.anchor),
                    tag: optional_string(scalar.tag),
                    quoted: scalar.quoted_implicit,
                }
            }
            unsafe_sys::YAML_SEQUENCE_START_EVENT => Event::SequenceStart {
                anchor: optional_string(event.data.sequence_start.anchor),
                tag: optional_string(event.data.sequence_start.tag),
            },
            unsafe_sys::YAML_SEQUENCE_END_EVENT => Event::SequenceEnd,
            unsafe_sys::YAML_MAPPING_START_EVENT => Event::MappingStart {
                anchor: optional_string(event.data.mapping_start.anchor),
                tag: optional_string(event.data.mapping_start.tag),
            },
            unsafe_sys::YAML_MAPPING_END_EVENT => Event::MappingEnd,
            _ => Event::Other,
        }
    }
}

fn parse_first_document(input: &str) -> Result<Option<Node>> {
    let mut parser = Parser::new(input)?;
    loop {
        match parser.next_event()? {
            Event::StreamStart => continue,
            Event::DocumentStart => {
                let node = parse_node(&mut parser)?;
                parser.next_event()?;
                return Ok(Some(node));
            }
            _ => return Ok(None),
        }
    }
}

fn parse_node(parser: &mut Parser) -> Result<Node> {
    let event = parser.next_event()?;
    node_from_event(parser, event)
}

fn node_from_event(parser: &mut Parser, event: Event) -> Result<Node> {
    match event {
        Event::Scalar {
            value,
            anchor,
            tag,
            quoted,
        } => Ok(Node::Scalar {
            value,
            anchor,
            tag,
            quoted,
        }),
        Event::Alias(anchor) => Ok(Node::Alias(anchor)),
        Event::SequenceStart { anchor, tag } => {
            let mut children = Vec::new();
            loop {
                let event = parser.next_event()?;
                if matches!(event, Event::SequenceEnd) {
                    break;
                }
                children.push(node_from_event(parser, event)?);
            }
            Ok(Node::Sequence {
                anchor,
                tag,
                children,
            })
        }
        Event::MappingStart { anchor, tag } => {
            let mut children = Vec::new();
            loop {
                let event = parser.next_event()?;
                if matches!(event, Event::MappingEnd) {
                    break;
                }
                children.push(node_from_event(parser, event)?);
            }
            Ok(Node::Mapping {
                anchor,
                tag,
                children,
            })
        }
        _ => Err(Error::Emit("unexpected parser event".to_owned())),
    }
}

struct Loader<'a> {
    permitted_classes: &'a [&'a str],
    permitted_symbols: &'a [&'a str],
    aliases: bool,
}

enum ScalarTag {
    Tokenize,
    Binary,
    Str(Option<String>),
    Symbol,
    Float,
    RequiresClass(String),
}

enum CollectionTag {
    Plain,
    Indifferent,
    RequiresClass(String),
    Unsupported,
}

fn suffixed(tag: &str, prefix: &str) -> Option<Option<String>> {
    if tag == prefix {
        return Some(None);
    }
    tag.strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix(':'))
        .map(|class| Some(class.to_owned()))
}

fn optional_suffixed(tag: &str, prefix: &str) -> Option<Option<String>> {
    if !tag.starts_with(prefix) {
        return None;
    }
    let rest = &tag[prefix.len()..];
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    Some(if rest.is_empty() {
        None
    } else {
        Some(rest.to_owned())
    })
}

fn string_tag(tag: &str) -> Option<Option<String>> {
    if tag == TAG_STR {
        return Some(None);
    }
    suffixed(tag, "!str").or_else(|| suffixed(tag, "!ruby/string"))
}

fn scalar_tag(tag: &str) -> ScalarTag {
    if tag == "!binary" || tag == TAG_BINARY {
        return ScalarTag::Binary;
    }
    if let Some(class) = string_tag(tag) {
        return ScalarTag::Str(class);
    }
    match tag {
        "!ruby/object:BigDecimal" => return ScalarTag::RequiresClass("BigDecimal".to_owned()),
        "!ruby/object:DateTime" => return ScalarTag::RequiresClass("DateTime".to_owned()),
        "!ruby/encoding" => return ScalarTag::RequiresClass("Encoding".to_owned()),
        "!ruby/object:Complex" => return ScalarTag::RequiresClass("Complex".to_owned()),
        "!ruby/object:Rational" => return ScalarTag::RequiresClass("Rational".to_owned()),
        "!ruby/regexp" => return ScalarTag::RequiresClass("Regexp".to_owned()),
        "!ruby/range" => return ScalarTag::RequiresClass("Range".to_owned()),
        TAG_FLOAT | "!float" => return ScalarTag::Float,
        _ => {}
    }
    if tag == "!ruby/class" || tag == "!ruby/module" {
        return ScalarTag::RequiresClass(String::new());
    }
    if tag.starts_with("!ruby/sym") {
        return ScalarTag::Symbol;
    }
    ScalarTag::Tokenize
}

fn collection_tag_for_mapping(tag: &str) -> CollectionTag {
    if let Some(class) = optional_suffixed(tag, "!ruby/struct") {
        return CollectionTag::RequiresClass(class.unwrap_or_else(|| "Struct".to_owned()));
    }
    if tag.starts_with("!ruby/data") {
        let class = optional_suffixed(tag, "!ruby/data-with-ivars")
            .or_else(|| optional_suffixed(tag, "!ruby/data"))
            .flatten();
        return CollectionTag::RequiresClass(class.unwrap_or_else(|| "Data".to_owned()));
    }
    if let Some(class) = optional_suffixed(tag, "!ruby/object") {
        let name = class.unwrap_or_else(|| "Object".to_owned());
        if name == "Hash" {
            return CollectionTag::Plain;
        }
        return CollectionTag::RequiresClass(name);
    }
    if let Some(class) = string_tag(tag) {
        return match class {
            None => CollectionTag::Unsupported,
            Some(name) => CollectionTag::RequiresClass(name),
        };
    }
    if let Some(rest) = tag.strip_prefix("!ruby/array:") {
        return CollectionTag::RequiresClass(rest.to_owned());
    }
    if tag == "!ruby/range" {
        return CollectionTag::RequiresClass("Range".to_owned());
    }
    if let Some(class) = optional_suffixed(tag, "!ruby/exception") {
        return CollectionTag::RequiresClass(class.unwrap_or_else(|| "Exception".to_owned()));
    }
    if tag == "!set" || tag == TAG_SET {
        return CollectionTag::RequiresClass("Psych::Set".to_owned());
    }
    if tag.starts_with("!ruby/hash-with-ivars") {
        return match optional_suffixed(tag, "!ruby/hash-with-ivars").flatten() {
            Some(class) => CollectionTag::RequiresClass(class),
            None => CollectionTag::Unsupported,
        };
    }
    for prefix in ["!map:", "!ruby/hash:"] {
        if let Some(rest) = tag.strip_prefix(prefix) {
            return if rest == CLASS_HWIA {
                CollectionTag::Indifferent
            } else {
                CollectionTag::RequiresClass(rest.to_owned())
            };
        }
    }
    if tag == "!omap" || tag == TAG_OMAP {
        return CollectionTag::RequiresClass("Psych::Omap".to_owned());
    }
    if let Some(rest) = tag.strip_prefix("!ruby/marshalable:") {
        return CollectionTag::RequiresClass(rest.to_owned());
    }
    CollectionTag::Plain
}

fn collection_tag_for_sequence(tag: &str) -> CollectionTag {
    if tag == "!omap" || tag == TAG_OMAP {
        return CollectionTag::Unsupported;
    }
    for prefix in ["!seq:", "!ruby/array:"] {
        if let Some(rest) = tag.strip_prefix(prefix) {
            return CollectionTag::RequiresClass(rest.to_owned());
        }
    }
    CollectionTag::Plain
}

impl Loader<'_> {
    fn resolve_class(&self, name: &str) -> Result<()> {
        if name.is_empty() {
            return Ok(());
        }
        if self.permitted_classes.contains(&name) {
            Ok(())
        } else {
            Err(Error::DisallowedClass(name.to_owned()))
        }
    }

    fn symbolize(&self, name: &str) -> Result<Value> {
        if !self.permitted_symbols.is_empty() && !self.permitted_symbols.contains(&name) {
            return Err(Error::DisallowedClass("Symbol".to_owned()));
        }
        self.resolve_class("Symbol")?;
        Ok(Value::Symbol(name.to_owned()))
    }

    fn value_from_token(&self, token: scalar_scanner::Token) -> Result<Value> {
        match token {
            scalar_scanner::Token::Value(Value::Symbol(name)) => self.symbolize(&name),
            scalar_scanner::Token::Value(value) => Ok(value),
            scalar_scanner::Token::Date => {
                self.resolve_class("Date")?;
                Err(Error::Unsupported("Date".to_owned()))
            }
            scalar_scanner::Token::Time => {
                self.resolve_class("Time")?;
                Err(Error::Unsupported("Time".to_owned()))
            }
        }
    }

    fn requires_class(&self, name: &str, tag: &str) -> Error {
        match self.resolve_class(name) {
            Ok(()) => Error::Unsupported(tag.to_owned()),
            Err(error) => error,
        }
    }

    fn accept(&self, node: &Node, anchors: &mut Vec<(String, Value)>) -> Result<Value> {
        match node {
            Node::Alias(anchor) => {
                if !self.aliases {
                    return Err(Error::AliasesNotEnabled);
                }
                anchors
                    .iter()
                    .rev()
                    .find(|(name, _)| name == anchor)
                    .map(|(_, value)| value.clone())
                    .ok_or_else(|| Error::AnchorNotDefined(anchor.clone()))
            }
            Node::Scalar { .. } => self.scalar(node, anchors),
            Node::Sequence { .. } => self.sequence(node, anchors),
            Node::Mapping { .. } => self.mapping(node, anchors),
        }
    }

    fn remember(&self, node: &Node, value: Value, anchors: &mut Vec<(String, Value)>) -> Value {
        if let Some(anchor) = node.anchor() {
            match anchors.iter_mut().rev().find(|(name, _)| name == anchor) {
                Some(slot) => slot.1 = value.clone(),
                None => anchors.push((anchor.to_owned(), value.clone())),
            }
        }
        value
    }

    fn scalar(&self, node: &Node, anchors: &mut Vec<(String, Value)>) -> Result<Value> {
        let Node::Scalar {
            value, tag, quoted, ..
        } = node
        else {
            unreachable!("scalar node");
        };
        let resolved = if *quoted {
            Value::Str(value.clone())
        } else {
            match tag.as_deref() {
                None => self.value_from_token(scalar_scanner::tokenize(value))?,
                Some(tag) => match scalar_tag(tag) {
                    ScalarTag::Tokenize => {
                        self.value_from_token(scalar_scanner::tokenize(value))?
                    }
                    ScalarTag::Binary => {
                        Value::Str(String::from_utf8_lossy(&base64::decode64(value)).into_owned())
                    }
                    ScalarTag::Str(None) => Value::Str(value.clone()),
                    ScalarTag::Str(Some(class)) => {
                        return Err(self.requires_class(&class, tag));
                    }
                    ScalarTag::Symbol => self.symbolize(value)?,
                    ScalarTag::Float => {
                        match self.value_from_token(scalar_scanner::tokenize(value))? {
                            Value::Float(number) => Value::Float(number),
                            Value::Int(digits) => Value::Float(
                                digits
                                    .parse::<f64>()
                                    .map_err(|_| Error::Unsupported("Float()".to_owned()))?,
                            ),
                            _ => return Err(Error::Unsupported("Float()".to_owned())),
                        }
                    }
                    ScalarTag::RequiresClass(name) => {
                        let name = if name.is_empty() { value.clone() } else { name };
                        return Err(self.requires_class(&name, tag));
                    }
                },
            }
        };
        Ok(self.remember(node, resolved, anchors))
    }

    fn sequence(&self, node: &Node, anchors: &mut Vec<(String, Value)>) -> Result<Value> {
        let Node::Sequence { children, tag, .. } = node else {
            unreachable!("sequence node");
        };
        if let Some(tag) = tag.as_deref() {
            match collection_tag_for_sequence(tag) {
                CollectionTag::Plain => {}
                CollectionTag::Indifferent => {}
                CollectionTag::Unsupported => return Err(Error::Unsupported(tag.to_owned())),
                CollectionTag::RequiresClass(name) => return Err(self.requires_class(&name, tag)),
            }
        }
        self.remember(node, Value::Array(Vec::new()), anchors);
        let mut items = Vec::with_capacity(children.len());
        for child in children {
            items.push(self.accept(child, anchors)?);
        }
        Ok(self.remember(node, Value::Array(items), anchors))
    }

    fn mapping(&self, node: &Node, anchors: &mut Vec<(String, Value)>) -> Result<Value> {
        let Node::Mapping { children, tag, .. } = node else {
            unreachable!("mapping node");
        };
        let indifferent = match tag.as_deref() {
            None => false,
            Some(tag) => match collection_tag_for_mapping(tag) {
                CollectionTag::Plain => false,
                CollectionTag::Indifferent => true,
                CollectionTag::Unsupported => return Err(Error::Unsupported(tag.to_owned())),
                CollectionTag::RequiresClass(name) => return Err(self.requires_class(&name, tag)),
            },
        };

        self.remember(node, Value::Hash(Vec::new()), anchors);
        let mut entries: Vec<(Value, Value)> = Vec::new();
        let mut index = 0;
        while index + 1 < children.len() {
            let key_node = &children[index];
            let value_node = &children[index + 1];
            index += 2;
            let key = self.accept(key_node, anchors)?;
            let value = self.accept(value_node, anchors)?;
            let is_merge = key.as_str() == Some("<<") && key_node.tag() != Some(TAG_STR);
            if !is_merge {
                insert(&mut entries, key, value);
                continue;
            }
            match value_node {
                Node::Alias(_) | Node::Mapping { .. } => match value.entries() {
                    Some(merged) => merge_into(&mut entries, &merged.clone()),
                    None => insert(&mut entries, key, value),
                },
                Node::Sequence { .. } => {
                    let mut combined: Vec<(Value, Value)> = Vec::new();
                    let mut mergeable = true;
                    if let Value::Array(items) = &value {
                        for item in items.iter().rev() {
                            match item.entries() {
                                Some(merged) => merge_into(&mut combined, &merged.clone()),
                                None => {
                                    mergeable = false;
                                    break;
                                }
                            }
                        }
                    } else {
                        mergeable = false;
                    }
                    if mergeable {
                        merge_into(&mut entries, &combined);
                    } else {
                        insert(&mut entries, key, value);
                    }
                }
                Node::Scalar { .. } => insert(&mut entries, key, value),
            }
        }

        let value = if indifferent {
            Value::IndifferentHash(indifferent_entries(entries))
        } else {
            Value::Hash(entries)
        };
        Ok(self.remember(node, value, anchors))
    }
}

fn insert(entries: &mut Vec<(Value, Value)>, key: Value, value: Value) {
    match entries.iter_mut().find(|(existing, _)| *existing == key) {
        Some(slot) => slot.1 = value,
        None => entries.push((key, value)),
    }
}

fn merge_into(entries: &mut Vec<(Value, Value)>, merged: &[(Value, Value)]) {
    for (key, value) in merged {
        insert(entries, key.clone(), value.clone());
    }
}

fn indifferent_entries(entries: Vec<(Value, Value)>) -> Vec<(Value, Value)> {
    entries
        .into_iter()
        .map(|(key, value)| (indifferent_key(key), indifferent_value(value)))
        .collect()
}

fn indifferent_key(key: Value) -> Value {
    match key {
        Value::Symbol(name) | Value::Str(name) => Value::Str(name),
        other => other,
    }
}

fn indifferent_value(value: Value) -> Value {
    match value {
        Value::Hash(nested) | Value::IndifferentHash(nested) => {
            Value::IndifferentHash(indifferent_entries(nested))
        }
        Value::Array(items) => Value::Array(items.into_iter().map(indifferent_value).collect()),
        other => other,
    }
}

pub fn inspect(value: &Value) -> String {
    match value {
        Value::Null => "nil".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(digits) => digits.clone(),
        Value::Float(number) => ruby_float_to_s(*number),
        Value::Str(text) => crate::vendor::ruby_string::inspect(text),
        Value::Symbol(name) => format!(":{name}"),
        Value::Array(items) => {
            let rendered: Vec<String> = items.iter().map(inspect).collect();
            format!("[{}]", rendered.join(", "))
        }
        Value::Hash(entries) | Value::IndifferentHash(entries) => {
            if entries.is_empty() {
                return "{}".to_owned();
            }
            let rendered: Vec<String> = entries
                .iter()
                .map(|(key, entry)| format!("{} => {}", inspect(key), inspect(entry)))
                .collect();
            format!("{{{}}}", rendered.join(", "))
        }
    }
}

pub fn to_tagged_json(value: &Value) -> serde_json::Value {
    use serde_json::json;
    match value {
        Value::Null => json!({ "t": "null" }),
        Value::Bool(flag) => json!({ "t": "bool", "v": flag }),
        Value::Int(digits) => json!({ "t": "int", "v": digits }),
        Value::Float(number) => {
            let rendered = if number.is_nan() {
                "nan".to_owned()
            } else if number.is_infinite() {
                if number.is_sign_positive() {
                    "inf".to_owned()
                } else {
                    "-inf".to_owned()
                }
            } else {
                ruby_float_to_s(*number)
            };
            json!({ "t": "float", "v": rendered })
        }
        Value::Str(text) => json!({ "t": "str", "v": text }),
        Value::Symbol(name) => json!({ "t": "sym", "v": name }),
        Value::Array(items) => {
            let rendered: Vec<serde_json::Value> = items.iter().map(to_tagged_json).collect();
            json!({ "t": "arr", "v": rendered })
        }
        Value::Hash(entries) => json!({ "t": "hash", "v": tagged_entries(entries) }),
        Value::IndifferentHash(entries) => json!({ "t": "hwia", "v": tagged_entries(entries) }),
    }
}

fn tagged_entries(entries: &[(Value, Value)]) -> Vec<serde_json::Value> {
    entries
        .iter()
        .map(|(key, value)| {
            serde_json::Value::Array(vec![to_tagged_json(key), to_tagged_json(value)])
        })
        .collect()
}

pub fn from_tagged_json(document: &serde_json::Value) -> Option<Value> {
    let kind = document.get("t")?.as_str()?;
    let payload = document.get("v");
    match kind {
        "null" => Some(Value::Null),
        "bool" => Some(Value::Bool(payload?.as_bool()?)),
        "int" => Some(Value::Int(payload?.as_str()?.to_owned())),
        "float" => {
            let rendered = payload?.as_str()?;
            Some(Value::Float(match rendered {
                "nan" => f64::NAN,
                "inf" => f64::INFINITY,
                "-inf" => f64::NEG_INFINITY,
                other => other.parse().ok()?,
            }))
        }
        "str" => Some(Value::Str(payload?.as_str()?.to_owned())),
        "sym" => Some(Value::Symbol(payload?.as_str()?.to_owned())),
        "arr" => {
            let mut items = Vec::new();
            for item in payload?.as_array()? {
                items.push(from_tagged_json(item)?);
            }
            Some(Value::Array(items))
        }
        "hash" | "hwia" => {
            let mut entries = Vec::new();
            for pair in payload?.as_array()? {
                let pair = pair.as_array()?;
                entries.push((
                    from_tagged_json(pair.first()?)?,
                    from_tagged_json(pair.get(1)?)?,
                ));
            }
            Some(if kind == "hwia" {
                Value::IndifferentHash(entries)
            } else {
                Value::Hash(entries)
            })
        }
        _ => None,
    }
}
