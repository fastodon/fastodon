use std::collections::HashMap;

use indexmap::IndexMap;
use openssl::hash::MessageDigest;
use openssl::pkey::{PKey, Private};
use openssl::sign::Verifier;

use crate::vendor::rack_request;
use crate::vendor::ruby_string;
use crate::vendor::starry::{self, InnerList, Input, Item, Member, Parameters, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinzerError(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError(pub String);

fn error<T>(message: impl Into<String>) -> Result<T, LinzerError> {
    Err(LinzerError(message.into()))
}

#[derive(Debug, Clone, Default)]
pub struct RackRequest {
    pub env: HashMap<String, String>,
    pub params: IndexMap<String, ParamValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParamValue {
    Flat(String),
    Nested,
}

impl RackRequest {
    fn get(&self, key: &str) -> Option<&str> {
        self.env.get(key).map(String::as_str)
    }

    fn request_method(&self) -> Option<&str> {
        self.get("REQUEST_METHOD")
    }

    fn script_name(&self) -> &str {
        self.get("SCRIPT_NAME").unwrap_or("")
    }

    fn path_info(&self) -> &str {
        self.get("PATH_INFO").unwrap_or("")
    }

    fn query_string(&self) -> &str {
        self.get("QUERY_STRING").unwrap_or("")
    }

    fn path(&self) -> String {
        format!("{}{}", self.script_name(), self.path_info())
    }

    pub fn fullpath(&self) -> String {
        if self.query_string().is_empty() {
            self.path()
        } else {
            format!("{}?{}", self.path(), self.query_string())
        }
    }

    pub fn scheme(&self) -> Option<String> {
        rack_request::scheme(|key| self.get(key))
    }

    pub fn authority(&self) -> Option<String> {
        self.forwarded_authority()
            .or_else(|| self.get("HTTP_HOST").map(str::to_string))
            .or_else(|| self.server_authority())
    }

    fn forwarded_authority(&self) -> Option<String> {
        rack_request::forwarded_authority(|key| self.get(key))
    }

    fn server_authority(&self) -> Option<String> {
        let host = self.get("SERVER_NAME")?;
        match self.get("SERVER_PORT") {
            Some(port) => Some(format!("{host}:{port}")),
            None => Some(host.to_string()),
        }
    }

    /// `host`: `None` when the authority does not parse.
    pub fn host(&self) -> Option<String> {
        rack_request::split_authority(&self.authority()?).map(|parts| parts.host)
    }

    /// `port`: the authority's, the last forwarded one, the scheme's default, or
    /// `SERVER_PORT` (a string upstream, read here as `to_i`).
    pub fn port(&self) -> i64 {
        self.authority()
            .and_then(|authority| rack_request::split_authority(&authority))
            .and_then(|parts| parts.port)
            .or_else(|| {
                self.forwarded_port()
                    .and_then(|ports| ports.last().copied())
            })
            .or_else(|| rack_request::default_port(self.scheme().as_deref()))
            .unwrap_or_else(|| {
                self.get("SERVER_PORT")
                    .map(crate::vendor::ruby_coerce::to_i)
                    .unwrap_or(0)
            })
    }

    fn forwarded_port(&self) -> Option<Vec<i64>> {
        rack_request::forwarded_port(
            |key| self.get(key),
            |authority| rack_request::split_authority(authority).and_then(|parts| parts.port),
        )
    }

    /// `host_with_port(authority)`: the host alone when the port is the scheme's default,
    /// `None` when the authority does not parse.
    fn host_with_port(&self, authority: Option<String>) -> Option<String> {
        let parts = rack_request::split_authority(authority.as_deref()?)?;
        if parts.port == rack_request::default_port(self.scheme().as_deref()) {
            Some(parts.host)
        } else {
            authority
        }
    }

    /// `url`: `base_url` falls back to the server authority when the request's does not parse.
    fn url(&self) -> String {
        let host_with_port = self
            .host_with_port(self.authority())
            .or_else(|| self.host_with_port(self.server_authority()))
            .unwrap_or_default();
        format!(
            "{}://{host_with_port}{}",
            self.scheme().unwrap_or_default(),
            self.fullpath()
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldId {
    pub field_name: String,
    pub item: Option<Item>,
}

impl FieldId {
    pub fn new(field_name: &str) -> Self {
        FieldId {
            field_name: field_name.to_string(),
            item: parse_identifier(field_name).ok(),
        }
    }

    pub fn derived(&self) -> bool {
        match self.item.as_ref().map(|i| &i.value) {
            Some(Value::String(s)) => s.starts_with('@'),
            Some(Value::Token(s)) => s.starts_with('@'),
            _ => false,
        }
    }

    pub fn serialize(&self) -> Result<String, LinzerError> {
        match &self.item {
            None => error(format!(
                "Invalid component identifier: '{}'!",
                self.field_name
            )),
            Some(item) => match starry::serialize(&Input::Item(item.clone())) {
                Ok(Some(text)) => Ok(text),
                _ => error(format!(
                    "Invalid component identifier: '{}'!",
                    self.field_name
                )),
            },
        }
    }
}

fn parse_identifier(field_name: &str) -> Result<Item, LinzerError> {
    let parse_error = || {
        LinzerError(format!(
            "Failed to parse component identifier: '{field_name}'!"
        ))
    };

    if field_name.contains("\";") || field_name.starts_with('"') {
        starry::parse_item(field_name).map_err(|_| parse_error())
    } else if field_name.contains(';') {
        parse_unserialized_input(field_name).map_err(|_| parse_error())
    } else if field_name.starts_with('@') || starts_a_line_with_lowercase(field_name) {
        let serialized = starry::serialize(&Input::Bare(Value::String(field_name.to_string())))
            .map_err(|_| LinzerError("SerializeError".to_string()))?
            .unwrap_or_default();
        starry::parse_item(&serialized).map_err(|_| parse_error())
    } else {
        error(format!("Invalid component identifier: '{field_name}'!"))
    }
}

fn starts_a_line_with_lowercase(value: &str) -> bool {
    value
        .split('\n')
        .any(|line| line.starts_with(|c: char| c.is_ascii_lowercase()))
}

fn parse_unserialized_input(field_name: &str) -> Result<Item, starry::ParseError> {
    let mut parts = field_name.split(';');
    let field = parts.next().unwrap_or("");
    let serialized = starry::serialize(&Input::Bare(Value::String(field.to_string())))
        .map_err(|_| starry::ParseError)?
        .unwrap_or_default();
    let mut item = starry::parse_item(&serialized)?;
    item.parameters = collect_parameters(parts);
    Ok(item)
}

fn collect_parameters<'a>(raw: impl Iterator<Item = &'a str>) -> Parameters {
    let mut params = Parameters::new();
    for param in raw {
        match param.split_once('=') {
            None => {
                params.insert(param.to_string(), Value::Boolean(true));
            }
            Some((key, value)) => {
                if let Ok(item) = starry::parse_item(value) {
                    params.insert(key.to_string(), item.value);
                }
            }
        }
    }
    params
}

pub struct Message<'a> {
    pub request: &'a RackRequest,
}

const KNOWN_PARAMETERS: [&str; 6] = ["sf", "key", "bs", "req", "tr", "name"];

impl<'a> Message<'a> {
    pub fn new(request: &'a RackRequest) -> Self {
        Message { request }
    }

    pub fn header(&self, name: &str) -> Result<Option<String>, LinzerError> {
        Ok(self
            .request
            .get(&rack_header_name(name)?)
            .map(str::to_string))
    }

    pub fn component_value(&self, component: &str) -> Result<Option<String>, LinzerError> {
        let field_id = self.parse_field_name(component)?;
        let Some(field_id) = field_id else {
            return Ok(None);
        };
        Ok(self.value_for(&field_id))
    }

    pub fn value_for(&self, field_id: &FieldId) -> Option<String> {
        let item = field_id.item.clone()?;
        let kind = if field_id.derived() {
            Kind::Derived
        } else {
            Kind::Field
        };
        self.retrieve(item, kind)
    }

    pub fn has_field(&self, component: &str) -> Result<bool, LinzerError> {
        Ok(self.component_value(component)?.is_some())
    }

    fn parse_field_name(&self, field_name: &str) -> Result<Option<FieldId>, LinzerError> {
        let field_id = FieldId::new(field_name);
        let Some(item) = &field_id.item else {
            return Ok(None);
        };
        if item.value == Value::String("@status".to_string()) {
            return error("@status component identifier is invalid in a request message");
        }
        Ok(Some(field_id))
    }

    fn validate_parameters(&self, name: &Item, kind: Kind) -> bool {
        if name
            .parameters
            .keys()
            .any(|p| !KNOWN_PARAMETERS.contains(&p.as_str()))
        {
            return false;
        }
        let has_name = truthy(name.parameters.get("name"));
        let has_req = truthy(name.parameters.get("req"));
        let has_sf = truthy(name.parameters.get("sf")) || name.parameters.contains_key("key");
        let has_bs = truthy(name.parameters.get("bs"));

        if has_name && name.value != Value::String("@query-param".to_string()) {
            return false;
        }
        if kind == Kind::Derived && truthy(name.parameters.get("tr")) {
            return false;
        }
        if has_sf && has_bs {
            return false;
        }
        if has_req {
            return false;
        }
        true
    }

    fn retrieve(&self, name: Item, kind: Kind) -> Option<String> {
        if !name.parameters.is_empty() && !self.validate_parameters(&name, kind) {
            return None;
        }
        let has_sf = truthy(name.parameters.get("sf")) || name.parameters.contains_key("key");
        let has_bs = truthy(name.parameters.get("bs"));

        let value = match kind {
            Kind::Derived => self.derived(&name),
            Kind::Field => self.field(&name),
        };

        if has_sf {
            let key = match name.parameters.get("key") {
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => None,
                None => None,
            };
            self.structured_field(value?.as_str(), key.as_deref())
        } else if has_bs {
            let value = value?;
            starry::serialize(&Input::Bare(Value::ByteSequence(value.into_bytes())))
                .ok()
                .flatten()
        } else {
            value
        }
    }

    fn structured_field(&self, value: &str, key: Option<&str>) -> Option<String> {
        let dict = starry::parse_dictionary(value).ok()?;
        match key {
            Some(key) => {
                let member = dict.get(key)?;
                let input = match member {
                    Member::InnerList(list) => Input::List(vec![Member::InnerList(list.clone())]),
                    Member::Item(item) => Input::Item(item.clone()),
                    Member::Bare(bare) => Input::Bare(bare.clone()),
                };
                starry::serialize(&input).ok().flatten()
            }
            None => starry::serialize(&Input::Dictionary(dict)).ok().flatten(),
        }
    }

    fn field(&self, name: &Item) -> Option<String> {
        if truthy(name.parameters.get("tr")) {
            return None;
        }
        let item_value = ruby_to_s(&name.value);
        let header = rack_header_name(&item_value).ok()?;
        self.request
            .get(&header)
            .map(|value| ruby_string::strip(value).to_string())
    }

    fn derived(&self, name: &Item) -> Option<String> {
        let value_name = ruby_to_s(&name.value);
        let method = derived_component(&value_name);

        let value = match value_name.as_str() {
            "@query" => self.derive(method?),
            "@query-param" => self.query_param(name),
            _ => None,
        };

        if method.is_none() && value.is_none() {
            return None;
        }
        match value {
            Some(value) => Some(value),
            None => self.derive(method?),
        }
    }

    fn derive(&self, method: DerivedMethod) -> Option<String> {
        match method {
            DerivedMethod::RequestMethod => self.request.request_method().map(str::to_string),
            DerivedMethod::Authority => self.request.authority().map(|v| ruby_string::downcase(&v)),
            DerivedMethod::PathInfo => Some(self.request.path_info().to_string()),
            DerivedMethod::Status => None,
            DerivedMethod::Url => Some(self.request.url()),
            DerivedMethod::Scheme => self.request.scheme().map(|v| ruby_string::downcase(&v)),
            DerivedMethod::Fullpath => Some(self.request.fullpath()),
            DerivedMethod::QueryString => Some(format!("?{}", self.request.query_string())),
        }
    }

    fn query_param(&self, name: &Item) -> Option<String> {
        let param_name = match name.parameters.get("name") {
            Some(Value::String(s)) => s.clone(),
            Some(other) => ruby_to_s(other),
            None => return None,
        };
        let decoded = crate::vendor::rack::unescape_path(&param_name);
        match self.request.params.get(&decoded) {
            Some(ParamValue::Flat(value)) => Some(encode_uri_component(value)),
            Some(ParamValue::Nested) => None,
            None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Derived,
    Field,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DerivedMethod {
    RequestMethod,
    Authority,
    PathInfo,
    Status,
    Url,
    Scheme,
    Fullpath,
    QueryString,
}

fn derived_component(name: &str) -> Option<DerivedMethod> {
    match name {
        "@method" => Some(DerivedMethod::RequestMethod),
        "@authority" => Some(DerivedMethod::Authority),
        "@path" => Some(DerivedMethod::PathInfo),
        "@status" => Some(DerivedMethod::Status),
        "@target-uri" => Some(DerivedMethod::Url),
        "@scheme" => Some(DerivedMethod::Scheme),
        "@request-target" => Some(DerivedMethod::Fullpath),
        "@query" => Some(DerivedMethod::QueryString),
        _ => None,
    }
}

fn rack_header_name(field_name: &str) -> Result<String, LinzerError> {
    if field_name.is_empty() {
        return error("Invalid header name: ''");
    }
    let rack_name = ruby_string::upcase(field_name).replace('-', "_");
    match ruby_string::downcase(field_name).as_str() {
        "content-type" | "content-length" => Ok(rack_name),
        _ => Ok(format!("HTTP_{rack_name}")),
    }
}

fn ruby_to_s(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Token(s) => s.clone(),
        Value::Integer(n) => n.to_string(),
        Value::Decimal(f) => {
            let mut s = format!("{f}");
            if !s.contains('.') {
                s.push_str(".0");
            }
            s
        }
        Value::Boolean(b) => b.to_string(),
        Value::ByteSequence(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(Value::Boolean(b)) => *b,
        Some(_) => true,
    }
}

fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'*' | b'-' | b'.' | b'_') {
            out.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub metadata: Vec<String>,
    pub value: Vec<u8>,
    pub label: String,
    pub parameters: Parameters,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ComponentName {
    Value(Value),
    Serialized(String),
}

impl ComponentName {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            ComponentName::Value(Value::String(s)) => Some(s),
            ComponentName::Serialized(s) => Some(s),
            _ => None,
        }
    }

    pub fn starts_with_at(&self) -> Option<bool> {
        match self {
            ComponentName::Value(Value::String(s)) | ComponentName::Value(Value::Token(s)) => {
                Some(s.starts_with('@'))
            }
            ComponentName::Serialized(s) => Some(s.starts_with('@')),
            ComponentName::Value(_) => None,
        }
    }
}

impl Signature {
    pub fn build(
        headers: &IndexMap<String, Option<String>>,
        label: Option<&str>,
    ) -> Result<Signature, LinzerError> {
        if headers.is_empty() {
            return error("Cannot build signature: No request headers found");
        }
        let headers: IndexMap<String, Option<String>> = headers
            .iter()
            .map(|(k, v)| (ruby_string::downcase(k), v.clone()))
            .collect();

        if !headers.contains_key("signature-input") {
            return error("Cannot build signature: No \"signature-input\" header found");
        }
        if !headers.contains_key("signature") {
            return error("Cannot build signature: No \"signature\" header found");
        }

        let input = parse_structured_field(&headers, "signature-input")?;
        if input.len() > 1 && label.is_none() {
            return error("Multiple signatures found but none was selected.");
        }
        let label = match label {
            Some(label) => label.to_string(),
            None => match input.keys().next() {
                Some(key) => key.clone(),
                None => {
                    return error("Signature label not found: \"\"");
                }
            },
        };

        let signature = parse_structured_field(&headers, "signature")?;
        let Some(member) = signature.get(&label) else {
            return error(format!("Signature label not found: \"{label}\""));
        };

        let raw_signature = match member {
            Member::Item(item) => match &item.value {
                Value::ByteSequence(bytes) => bytes.clone(),
                Value::String(s) => s.clone().into_bytes(),
                _ => return error("Unexpected value for the signature field."),
            },
            Member::Bare(Value::ByteSequence(bytes)) => bytes.clone(),
            Member::Bare(Value::String(s)) => s.clone().into_bytes(),
            _ => return error("Unexpected value for the signature field."),
        };

        let Member::InnerList(list) = &input[&label] else {
            return error("Unexpected value for covered components.");
        };

        let mut metadata = Vec::with_capacity(list.value.len());
        for component in &list.value {
            match starry::serialize_item(&Member::Item(component.clone())) {
                Ok(text) => metadata.push(text),
                Err(_) => return error("Unexpected value for covered components."),
            }
        }

        Ok(Signature {
            metadata,
            value: raw_signature,
            label,
            parameters: list.parameters.clone(),
        })
    }

    pub fn components(&self) -> Vec<ComponentName> {
        self.metadata
            .iter()
            .map(|c| match starry::parse_item(c) {
                Ok(item) if item.parameters.is_empty() => ComponentName::Value(item.value),
                Ok(item) => match starry::serialize(&Input::Item(item)) {
                    Ok(Some(text)) => ComponentName::Serialized(text),
                    _ => ComponentName::Serialized(c.clone()),
                },
                Err(_) => ComponentName::Serialized(c.clone()),
            })
            .collect()
    }

    pub fn created(&self) -> Result<Option<i64>, LinzerError> {
        match self.parameters.get("created") {
            None => Ok(None),
            Some(value) => match ruby_integer(value) {
                Some(n) => Ok(Some(n)),
                None => error("Signature has a non-integer `created` parameter"),
            },
        }
    }

    pub fn expired(&self, now: i64) -> Result<bool, LinzerError> {
        let Some(value) = self.parameters.get("expires") else {
            return Ok(false);
        };
        match ruby_integer(value) {
            Some(expires) => Ok(now >= expires),
            None => error("Signature has a non-integer `expires` parameter"),
        }
    }

    pub fn older_than(&self, seconds: i64, now: i64) -> Result<bool, LinzerError> {
        match self.created()? {
            None => error("Signature is missing the `created` parameter"),
            Some(created) => Ok(now.saturating_sub(created) > seconds),
        }
    }
}

fn parse_structured_field(
    headers: &IndexMap<String, Option<String>>,
    field_name: &str,
) -> Result<starry::Dictionary, LinzerError> {
    let Some(Some(value)) = headers.get(field_name) else {
        return error(format!("Cannot parse \"{field_name}\" field. Bailing out!"));
    };
    if !value.is_ascii() {
        return error(format!("Cannot parse \"{field_name}\" field. Bailing out!"));
    }
    starry::parse_dictionary(value)
        .map_err(|_| LinzerError(format!("Cannot parse \"{field_name}\" field. Bailing out!")))
}

fn ruby_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Integer(n) => Some(*n),
        Value::Decimal(f) => {
            if f.is_finite() {
                Some(f.trunc() as i64)
            } else {
                None
            }
        }
        Value::String(s) => ruby_integer_from_string(s),
        Value::ByteSequence(bytes) => match std::str::from_utf8(bytes) {
            Ok(s) => ruby_integer_from_string(s),
            Err(_) => None,
        },
        Value::Token(_) | Value::Boolean(_) => None,
    }
}

fn ruby_integer_from_string(input: &str) -> Option<i64> {
    let trimmed = input.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };

    let lower = rest.to_ascii_lowercase();
    let (radix, digits) = if let Some(d) = lower.strip_prefix("0x") {
        (16, d)
    } else if let Some(d) = lower.strip_prefix("0b") {
        (2, d)
    } else if let Some(d) = lower.strip_prefix("0o") {
        (8, d)
    } else if let Some(d) = lower.strip_prefix("0d") {
        (10, d)
    } else if lower.len() > 1 && lower.starts_with('0') {
        (8, &lower[1..])
    } else {
        (10, lower.as_str())
    };

    if digits.is_empty() {
        return None;
    }
    let mut cleaned = String::with_capacity(digits.len());
    let mut previous_was_underscore = false;
    for (index, c) in digits.char_indices() {
        if c == '_' {
            if index == 0 || previous_was_underscore || index + 1 == digits.len() {
                return None;
            }
            previous_was_underscore = true;
            continue;
        }
        previous_was_underscore = false;
        cleaned.push(c);
    }
    let magnitude = i64::from_str_radix(&cleaned, radix).ok()?;
    Some(if negative { -magnitude } else { magnitude })
}

pub trait SignatureSource {
    fn value_for(&self, field_id: &FieldId) -> Option<String>;
    fn has_field(&self, component: &str) -> Result<bool, LinzerError>;
}

impl SignatureSource for Message<'_> {
    fn value_for(&self, field_id: &FieldId) -> Option<String> {
        Message::value_for(self, field_id)
    }

    fn has_field(&self, component: &str) -> Result<bool, LinzerError> {
        Message::has_field(self, component)
    }
}

pub fn signature_base<S: SignatureSource + ?Sized>(
    message: &S,
    serialized_components: &[String],
    parameters: &Parameters,
) -> Result<String, LinzerError> {
    let mut base = String::new();
    for component in serialized_components {
        base.push_str(&signature_base_line(component, message)?);
        base.push('\n');
    }
    base.push_str(&signature_params_line(serialized_components, parameters)?);
    Ok(base)
}

fn signature_base_line<S: SignatureSource + ?Sized>(
    component: &str,
    message: &S,
) -> Result<String, LinzerError> {
    let field_id = FieldId::new(component);
    let serialized = field_id.serialize()?;
    let value = message.value_for(&field_id).unwrap_or_default();
    Ok(format!("{serialized}: {value}"))
}

fn signature_params_line(
    serialized_components: &[String],
    parameters: &Parameters,
) -> Result<String, LinzerError> {
    let mut identifiers = Vec::with_capacity(serialized_components.len());
    for component in serialized_components {
        match starry::parse_item(component) {
            Ok(item) => identifiers.push(item),
            Err(_) => return error("Cannot serialize signature parameters"),
        }
    }
    let list = InnerList {
        value: identifiers,
        parameters: parameters.clone(),
    };
    let params = match starry::serialize(&Input::List(vec![Member::InnerList(list)])) {
        Ok(Some(text)) => text,
        Ok(None) => String::new(),
        Err(_) => return error("Cannot serialize signature parameters"),
    };
    let name = starry::serialize(&Input::Bare(Value::String("@signature-params".to_string())))
        .map_err(|_| LinzerError("Cannot serialize signature parameters".to_string()))?
        .unwrap_or_default();
    Ok(format!("{name}: {params}"))
}

fn validate_components<S: SignatureSource + ?Sized>(
    message: &S,
    components: &[String],
) -> Result<(), LinzerError> {
    if components
        .iter()
        .any(|c| c == "\"@signature-params\"" || c.starts_with("\"@signature-params\""))
    {
        return error("Invalid component in signature input");
    }
    for component in components {
        if !message.has_field(component)? {
            return error(format!(
                "Cannot verify signature. Missing component in message: \"{component}\""
            ));
        }
    }
    validate_uniqueness(components)
}

fn validate_uniqueness(components: &[String]) -> Result<(), LinzerError> {
    let (at_prefixed, rest): (Vec<&String>, Vec<&String>) =
        components.iter().partition(|c| c.starts_with('@'));

    let mut unique = 0usize;
    for (index, group) in [at_prefixed, rest].iter().enumerate() {
        let mut seen: Vec<(Value, Parameters)> = Vec::new();
        for component in group.iter() {
            let text: &str = if index == 0 {
                &component[1..]
            } else {
                component
            };
            let Ok(item) = starry::parse_item(text) else {
                return error("Invalid signature. Duplicated component in signature input.");
            };
            let key = (item.value, item.parameters);
            if !seen.contains(&key) {
                seen.push(key);
                unique += 1;
            }
        }
    }

    if components.len() != unique {
        return error("Invalid signature. Duplicated component in signature input.");
    }
    Ok(())
}

/// The public key `Keypair#linzer_public_key` builds for the keypair's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicKey<'a> {
    /// `Linzer.new_rsa_v1_5_sha256_public_key`
    RsaV15Sha256(&'a str),
    /// `Linzer.new_ed25519_public_key`
    Ed25519(&'a str),
    /// `Linzer.new_ml_dsa_44_key`, on the OpenSSL backend.
    MlDsa44(&'a str),
}

impl PublicKey<'_> {
    /// `Linzer::MLDSA::OpenSSLKey#validate_signature_parameters`: an `alg` parameter must name
    /// the key's own algorithm, as a string. The other keys do not check it.
    fn validate_signature_parameters(&self, parameters: &Parameters) -> Result<(), VerifyError> {
        let PublicKey::MlDsa44(_) = self else {
            return Ok(());
        };
        match parameters.get("alg") {
            None => Ok(()),
            Some(Value::String(algorithm)) if algorithm == "ml-dsa-44" => Ok(()),
            Some(supplied) => Err(VerifyError(format!(
                "Signature algorithm {} does not match key algorithm ml-dsa-44",
                ruby_to_s(supplied)
            ))),
        }
    }

    fn verify(&self, signature: &[u8], data: &[u8]) -> bool {
        match *self {
            PublicKey::RsaV15Sha256(pem) => rsa_v1_5_sha256_verify(pem, signature, data),
            PublicKey::Ed25519(pem) | PublicKey::MlDsa44(pem) => {
                verify_without_digest(pem, signature, data)
            }
        }
    }
}

/// `Linzer.verify(key, message, signature, no_older_than:)`: `Ok` or the `VerifyError` it
/// raises.
pub fn verify<S: SignatureSource + ?Sized>(
    key: PublicKey<'_>,
    message: &S,
    signature: &Signature,
    now: i64,
    no_older_than: Option<i64>,
) -> Result<(), VerifyError> {
    let to_verify_error = |e: LinzerError| VerifyError(e.0);

    key.validate_signature_parameters(&signature.parameters)?;

    validate_components(message, &signature.metadata).map_err(to_verify_error)?;

    if signature.expired(now).map_err(to_verify_error)? {
        return Err(VerifyError(
            "Signature has expired or is invalid".to_string(),
        ));
    }

    if let Some(seconds) = no_older_than {
        if signature
            .older_than(seconds, now)
            .map_err(to_verify_error)?
        {
            return Err(VerifyError(format!(
                "Signature created more than {seconds} seconds ago"
            )));
        }
    }

    let base = signature_base(message, &signature.metadata, &signature.parameters)
        .map_err(to_verify_error)?;

    if key.verify(&signature.value, base.as_bytes()) {
        Ok(())
    } else {
        Err(VerifyError(
            "Failed to verify message: Invalid signature.".to_string(),
        ))
    }
}

pub const DEFAULT_LABEL: &str = "sig1";

#[derive(Debug, Clone, Default)]
pub struct OutboundRequest {
    pub verb: String,
    pub uri: String,
    pub headers: IndexMap<String, String>,
}

impl OutboundRequest {
    pub fn new(verb: &str, uri: &str) -> Self {
        Self {
            verb: verb.to_owned(),
            uri: uri.to_owned(),
            headers: IndexMap::new(),
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .insert(name.to_ascii_lowercase(), value.to_owned());
        self
    }

    fn parsed(&self) -> Option<crate::vendor::ruby_uri::Uri> {
        crate::vendor::ruby_uri::parse(&self.uri).ok()
    }

    fn authority(&self) -> Option<String> {
        let uri = self.parsed()?;
        let host = uri.host?;
        let authority = match uri.port {
            Some(port) if !is_default_port(uri.scheme.as_deref(), port) => {
                format!("{host}:{port}")
            }
            _ => host,
        };
        Some(authority.to_lowercase())
    }

    fn request_uri(&self) -> Option<String> {
        let uri = self.parsed()?;
        let path = match uri.path.as_deref() {
            None | Some("") => "/".to_owned(),
            Some(path) => path.to_owned(),
        };
        Some(match uri.query {
            Some(query) => format!("{path}?{query}"),
            None => path,
        })
    }

    pub fn normalized_target_uri(&self) -> Option<String> {
        let mut uri = self.parsed()?;
        uri.host = uri.host.map(|host| host.to_lowercase());
        uri.scheme = uri.scheme.map(|scheme| scheme.to_lowercase());
        if uri
            .port
            .is_some_and(|port| is_default_port(uri.scheme.as_deref(), port))
        {
            uri.port = None;
        }
        if uri.path.as_deref().is_none_or(str::is_empty) {
            uri.path = Some("/".to_owned());
        }
        uri.fragment = None;
        Some(uri.to_s())
    }

    fn derived(&self, name: &str) -> Option<String> {
        match name {
            "@method" => Some(self.verb.to_uppercase()),
            "@target-uri" => self.normalized_target_uri(),
            "@authority" => self.authority(),
            "@scheme" => self.parsed()?.scheme.map(|scheme| scheme.to_lowercase()),
            "@request-target" => self.request_uri(),
            "@path" => self.parsed()?.path,
            "@query" => Some(format!("?{}", self.parsed()?.query.unwrap_or_default())),
            _ => None,
        }
    }
}

fn is_default_port(scheme: Option<&str>, port: u32) -> bool {
    matches!(
        (scheme.map(str::to_ascii_lowercase).as_deref(), port),
        (Some("http"), 80) | (Some("https"), 443)
    )
}

impl SignatureSource for OutboundRequest {
    fn value_for(&self, field_id: &FieldId) -> Option<String> {
        let item = field_id.item.clone()?;
        if !item.parameters.is_empty() {
            return None;
        }
        let Value::String(name) = &item.value else {
            return None;
        };
        if field_id.derived() {
            return self.derived(name);
        }
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(|value| ruby_string::strip(value).to_owned())
    }

    fn has_field(&self, component: &str) -> Result<bool, LinzerError> {
        let field_id = FieldId::new(component);
        if field_id.item.is_none() {
            return Ok(false);
        }
        Ok(SignatureSource::value_for(self, &field_id).is_some())
    }
}

#[derive(Debug, Clone, Default)]
pub struct OutboundResponse {
    pub status: u16,
    pub headers: IndexMap<String, String>,
}

impl OutboundResponse {
    pub fn new(status: u16) -> Self {
        Self {
            status,
            headers: IndexMap::new(),
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .insert(name.to_ascii_lowercase(), value.to_owned());
        self
    }
}

impl SignatureSource for OutboundResponse {
    fn value_for(&self, field_id: &FieldId) -> Option<String> {
        let item = field_id.item.clone()?;
        if !item.parameters.is_empty() {
            return None;
        }
        let Value::String(name) = &item.value else {
            return None;
        };
        if field_id.derived() {
            return (name == "@status").then(|| self.status.to_string());
        }
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(|value| ruby_string::strip(value).to_owned())
    }

    fn has_field(&self, component: &str) -> Result<bool, LinzerError> {
        let field_id = FieldId::new(component);
        if field_id.item.is_none() {
            return Ok(false);
        }
        Ok(SignatureSource::value_for(self, &field_id).is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureHeaders {
    pub signature_input: String,
    pub signature: String,
}

pub fn sign_ed25519(
    private_key_pem: &str,
    key_id: Option<&str>,
    request: &OutboundRequest,
    components: &[&str],
    created: i64,
    label: &str,
) -> Result<SignatureHeaders, LinzerError> {
    sign_ed25519_source(private_key_pem, key_id, request, components, created, label)
}

pub fn sign_ed25519_source<S: SignatureSource + ?Sized>(
    private_key_pem: &str,
    key_id: Option<&str>,
    request: &S,
    components: &[&str],
    created: i64,
    label: &str,
) -> Result<SignatureHeaders, LinzerError> {
    let serialized: Vec<String> = components
        .iter()
        .map(|component| FieldId::new(component).serialize())
        .collect::<Result<_, _>>()?;

    validate_components(request, &serialized)?;

    let mut parameters = Parameters::new();
    parameters.insert("created".to_owned(), Value::Integer(created));
    if let Some(key_id) = key_id {
        parameters.insert("keyid".to_owned(), Value::String(key_id.to_owned()));
    }

    let base = signature_base(request, &serialized, &parameters)?;
    let signature = ed25519_sign(private_key_pem, base.as_bytes())?;

    let mut identifiers = Vec::with_capacity(serialized.len());
    for component in &serialized {
        match starry::parse_item(component) {
            Ok(item) => identifiers.push(item),
            Err(_) => return error("Cannot serialize signature parameters"),
        }
    }

    let mut input_dictionary = starry::Dictionary::new();
    input_dictionary.insert(
        label.to_owned(),
        Member::InnerList(InnerList {
            value: identifiers,
            parameters,
        }),
    );
    let input = starry::serialize(&Input::Dictionary(input_dictionary))
        .map_err(|_| LinzerError("Cannot serialize signature input".to_owned()))?
        .unwrap_or_default();

    let mut value_dictionary = starry::Dictionary::new();
    value_dictionary.insert(
        label.to_owned(),
        Member::Item(Item {
            value: Value::ByteSequence(signature),
            parameters: Parameters::new(),
        }),
    );
    let value = starry::serialize(&Input::Dictionary(value_dictionary))
        .map_err(|_| LinzerError("Cannot serialize signature".to_owned()))?
        .unwrap_or_default();

    Ok(SignatureHeaders {
        signature_input: input,
        signature: value,
    })
}

pub fn sign_rsa_v1_5_sha256_source<S: SignatureSource + ?Sized>(
    private_key: &PKey<Private>,
    key_id: Option<&str>,
    request: &S,
    components: &[&str],
    created: i64,
    label: &str,
) -> Result<SignatureHeaders, LinzerError> {
    let serialized: Vec<String> = components
        .iter()
        .map(|component| FieldId::new(component).serialize())
        .collect::<Result<_, _>>()?;
    validate_components(request, &serialized)?;

    let mut parameters = Parameters::new();
    parameters.insert("created".to_owned(), Value::Integer(created));
    if let Some(key_id) = key_id {
        parameters.insert("keyid".to_owned(), Value::String(key_id.to_owned()));
    }

    let base = signature_base(request, &serialized, &parameters)?;
    let mut signer = openssl::sign::Signer::new(MessageDigest::sha256(), private_key)
        .map_err(|_| LinzerError("Key object is invalid!".to_owned()))?;
    let signature = signer
        .sign_oneshot_to_vec(base.as_bytes())
        .map_err(|_| LinzerError("Failed to sign message".to_owned()))?;

    let mut identifiers = Vec::with_capacity(serialized.len());
    for component in &serialized {
        match starry::parse_item(component) {
            Ok(item) => identifiers.push(item),
            Err(_) => return error("Cannot serialize signature parameters"),
        }
    }

    let mut input_dictionary = starry::Dictionary::new();
    input_dictionary.insert(
        label.to_owned(),
        Member::InnerList(InnerList {
            value: identifiers,
            parameters,
        }),
    );
    let signature_input = starry::serialize(&Input::Dictionary(input_dictionary))
        .map_err(|_| LinzerError("Cannot serialize signature input".to_owned()))?
        .unwrap_or_default();

    let mut value_dictionary = starry::Dictionary::new();
    value_dictionary.insert(
        label.to_owned(),
        Member::Item(Item {
            value: Value::ByteSequence(signature),
            parameters: Parameters::new(),
        }),
    );
    let signature = starry::serialize(&Input::Dictionary(value_dictionary))
        .map_err(|_| LinzerError("Cannot serialize signature".to_owned()))?
        .unwrap_or_default();

    Ok(SignatureHeaders {
        signature_input,
        signature,
    })
}

pub fn ed25519_sign(private_key_pem: &str, data: &[u8]) -> Result<Vec<u8>, LinzerError> {
    let key = PKey::private_key_from_pem(private_key_pem.as_bytes())
        .map_err(|_| LinzerError("Key object is invalid!".to_owned()))?;
    let mut signer = openssl::sign::Signer::new_without_digest(&key)
        .map_err(|_| LinzerError("Key object is invalid!".to_owned()))?;
    signer
        .sign_oneshot_to_vec(data)
        .map_err(|_| LinzerError("Failed to sign message".to_owned()))
}

pub fn ed25519_verify(public_key_pem: &str, signature: &[u8], data: &[u8]) -> bool {
    verify_without_digest(public_key_pem, signature, data)
}

/// A one-shot verification, as Ed25519 and ML-DSA keys do it (`material.verify(nil, ...)`).
fn verify_without_digest(public_key_pem: &str, signature: &[u8], data: &[u8]) -> bool {
    let Ok(key) = PKey::public_key_from_pem(public_key_pem.as_bytes()) else {
        return false;
    };
    let Ok(mut verifier) = Verifier::new_without_digest(&key) else {
        return false;
    };
    verifier.verify_oneshot(signature, data).unwrap_or(false)
}

pub fn rsa_v1_5_sha256_verify(public_key_pem: &str, signature: &[u8], data: &[u8]) -> bool {
    let Ok(key) = PKey::public_key_from_pem(public_key_pem.as_bytes()) else {
        return false;
    };
    let Ok(mut verifier) = Verifier::new(MessageDigest::sha256(), &key) else {
        return false;
    };
    verifier.update(data).is_ok() && verifier.verify(signature).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> RackRequest {
        let mut env = HashMap::new();
        env.insert("REQUEST_METHOD".into(), "POST".into());
        env.insert("PATH_INFO".into(), "/inbox".into());
        env.insert("QUERY_STRING".into(), "a=1".into());
        env.insert("HTTP_HOST".into(), "Local.Example".into());
        env.insert("rack.url_scheme".into(), "https".into());
        env.insert("HTTP_CONTENT_DIGEST".into(), " sha-256=:YWJj: ".into());
        env.insert("CONTENT_TYPE".into(), "application/activity+json".into());
        RackRequest {
            env,
            params: IndexMap::new(),
        }
    }

    #[test]
    fn derived_components_follow_rack() {
        let req = request();
        let message = Message::new(&req);
        assert_eq!(
            message.component_value("\"@method\"").unwrap().as_deref(),
            Some("POST")
        );
        assert_eq!(
            message
                .component_value("\"@authority\"")
                .unwrap()
                .as_deref(),
            Some("local.example")
        );
        assert_eq!(
            message.component_value("\"@path\"").unwrap().as_deref(),
            Some("/inbox")
        );
        assert_eq!(
            message
                .component_value("\"@target-uri\"")
                .unwrap()
                .as_deref(),
            Some("https://Local.Example/inbox?a=1")
        );
        assert_eq!(
            message.component_value("\"@query\"").unwrap().as_deref(),
            Some("?a=1")
        );
        assert_eq!(
            message
                .component_value("\"@request-target\"")
                .unwrap()
                .as_deref(),
            Some("/inbox?a=1")
        );
    }

    #[test]
    fn header_components_are_stripped_but_header_is_not() {
        let req = request();
        let message = Message::new(&req);
        assert_eq!(
            message
                .component_value("\"content-digest\"")
                .unwrap()
                .as_deref(),
            Some("sha-256=:YWJj:")
        );
        assert_eq!(
            message.header("content-digest").unwrap().as_deref(),
            Some(" sha-256=:YWJj: ")
        );
        assert_eq!(
            message
                .component_value("\"content-type\"")
                .unwrap()
                .as_deref(),
            Some("application/activity+json")
        );
    }

    #[test]
    fn status_is_invalid_on_a_request_and_req_is_dropped() {
        let req = request();
        let message = Message::new(&req);
        assert_eq!(
            message.component_value("\"@status\""),
            error("@status component identifier is invalid in a request message")
        );
        assert_eq!(message.component_value("\"date\";req").unwrap(), None);
    }

    #[test]
    fn absent_component_with_sf_fails_closed_instead_of_crashing() {
        let req = request();
        let message = Message::new(&req);
        assert_eq!(message.component_value("\"x-foo\";sf").unwrap(), None);
        assert_eq!(message.component_value("\"x-foo\";bs").unwrap(), None);
        assert_eq!(
            message.component_value("\"content-type\";sf").unwrap(),
            None
        );
    }

    #[test]
    fn ruby_integer_parses_bases_and_separators() {
        assert_eq!(ruby_integer_from_string("12"), Some(12));
        assert_eq!(ruby_integer_from_string(" 12 "), Some(12));
        assert_eq!(ruby_integer_from_string("012"), Some(10));
        assert_eq!(ruby_integer_from_string("0x10"), Some(16));
        assert_eq!(ruby_integer_from_string("1_0"), Some(10));
        assert_eq!(ruby_integer_from_string("_1"), None);
        assert_eq!(ruby_integer_from_string("1_"), None);
        assert_eq!(ruby_integer_from_string("1__0"), None);
        assert_eq!(ruby_integer_from_string("12abc"), None);
        assert_eq!(ruby_integer_from_string(""), None);
        assert_eq!(ruby_integer_from_string("-5"), Some(-5));
    }

    #[test]
    fn build_rejects_a_non_byte_sequence_signature_instead_of_crashing() {
        let mut headers = IndexMap::new();
        headers.insert(
            "signature-input".to_string(),
            Some("sig1=(\"@method\");created=1".to_string()),
        );
        headers.insert("signature".to_string(), Some("sig1=123".to_string()));
        assert!(Signature::build(&headers, None).is_err());
    }
}
