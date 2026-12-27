use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_json::truthy;
use crate::vendor::ruby_string::is_blank;
use std::collections::HashSet;

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;
use scraper::Html;
use serde_json::Value;

use crate::app::lib::nokogiri_handler::{casecmp, link_rel_include};
use crate::vendor::addressable_uri::Uri;
use crate::vendor::html_entities;

const SUPPORTED_TYPES: [&str; 2] = ["NewsArticle", "WebPage"];

const LINKABLE_SCHEMES: [&str; 2] = ["http", "https"];

const RUBY_ENCODINGS: &str = "
646 ANSI_X3.4-1968 ASCII ASCII-8BIT BINARY Big5 Big5-HKSCS Big5-HKSCS:2008
Big5-UAO CESU-8 CP1250 CP1251 CP1252 CP1253 CP1254 CP1255 CP1256 CP1257 CP1258
CP437 CP50220 CP50221 CP51932 CP65000 CP65001 CP720 CP737 CP775 CP850 CP852
CP855 CP857 CP860 CP861 CP862 CP863 CP864 CP865 CP866 CP869 CP874 CP878 CP932
CP936 CP949 CP950 CP951 EUC-CN EUC-JIS-2004 EUC-JISX0213 EUC-JP EUC-KR EUC-TW
Emacs-Mule GB12345 GB18030 GB1988 GB2312 GBK IBM037 IBM437 IBM720 IBM737 IBM775
IBM850 IBM852 IBM855 IBM857 IBM860 IBM861 IBM862 IBM863 IBM864 IBM865 IBM866
IBM869 ISO-2022-JP ISO-2022-JP-2 ISO-2022-JP-KDDI ISO-8859-1 ISO-8859-10
ISO-8859-11 ISO-8859-13 ISO-8859-14 ISO-8859-15 ISO-8859-16 ISO-8859-2
ISO-8859-3 ISO-8859-4 ISO-8859-5 ISO-8859-6 ISO-8859-7 ISO-8859-8 ISO-8859-9
ISO2022-JP ISO2022-JP2 ISO8859-1 ISO8859-10 ISO8859-11 ISO8859-13 ISO8859-14
ISO8859-15 ISO8859-16 ISO8859-2 ISO8859-3 ISO8859-4 ISO8859-5 ISO8859-6
ISO8859-7 ISO8859-8 ISO8859-9 KOI8-R KOI8-U MacJapan MacJapanese PCK SJIS
SJIS-DoCoMo SJIS-KDDI SJIS-SoftBank Shift_JIS TIS-620 UCS-2BE UCS-4BE UCS-4LE
US-ASCII UTF-16 UTF-16BE UTF-16LE UTF-32 UTF-32BE UTF-32LE UTF-7 UTF-8 UTF-8-HFS
UTF8-DoCoMo UTF8-KDDI UTF8-MAC UTF8-SoftBank Windows-1250 Windows-1251
Windows-1252 Windows-1253 Windows-1254 Windows-1255 Windows-1256 Windows-1257
Windows-1258 Windows-31J Windows-874 csWindows31J ebcdic-cp-us euc-jp-ms eucCN
eucJP eucJP-ms eucKR eucTW external filesystem internal locale macCentEuro
macCroatian macCyrillic macGreek macIceland macRoman macRomania macThai
macTurkish macUkraine stateless-ISO-2022-JP stateless-ISO-2022-JP-KDDI
";

fn ruby_recognizes_encoding(name: &str) -> bool {
    RUBY_ENCODINGS
        .split_ascii_whitespace()
        .any(|candidate| candidate.eq_ignore_ascii_case(name))
}

/// How bytes become text: an `encoding_rs` encoding, UTF-32 (which `encoding_rs` lacks), or Ruby's
/// ASCII-8BIT, which maps each byte to the code point of the same value.
#[derive(Clone, Copy)]
enum Charset {
    Bytes,
    Utf32 { big_endian: bool },
    Encoding(&'static Encoding),
}

/// The charset an encoding name stands for: a WHATWG label, or one of Ruby's names for an encoding
/// that the WHATWG spells differently.
fn charset_for_name(name: &str) -> Option<Charset> {
    let lowercase = name.to_ascii_lowercase();
    let label = match lowercase.as_str() {
        "ascii-8bit" | "binary" => return Some(Charset::Bytes),
        "utf-32" | "utf-32be" | "ucs-4be" => return Some(Charset::Utf32 { big_endian: true }),
        "utf-32le" | "ucs-4le" => return Some(Charset::Utf32 { big_endian: false }),
        "external" | "filesystem" | "internal" | "locale" | "utf-8-hfs" | "utf8-mac"
        | "cp65001" => "utf-8",
        "ucs-2be" => "utf-16be",
        "cp932" | "pck" | "macjapan" | "macjapanese" | "sjis-docomo" | "sjis-kddi"
        | "sjis-softbank" => "shift_jis",
        "eucjp" | "eucjp-ms" | "euc-jp-ms" | "cp51932" | "euc-jis-2004" | "euc-jisx0213" => {
            "euc-jp"
        }
        "cp936" | "euc-cn" | "euccn" => "gbk",
        "cp949" | "euckr" => "euc-kr",
        "cp950" | "cp951" | "big5-hkscs:2008" | "big5-uao" => "big5",
        "cp878" => "koi8-r",
        "cp874" => "windows-874",
        "macroman" => "macintosh",
        "maccyrillic" | "macukraine" => "x-mac-cyrillic",
        "iso2022-jp" => "iso-2022-jp",
        other => other,
    };
    Encoding::for_label(label.as_bytes())
        .filter(|encoding| *encoding != encoding_rs::REPLACEMENT)
        .map(Charset::Encoding)
}

fn bytes_as_chars(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

/// Decodes `bytes` as `charset`, or `None` if they are malformed in it.
fn decode(bytes: &[u8], charset: Charset) -> Option<String> {
    match charset {
        Charset::Bytes => Some(bytes_as_chars(bytes)),
        Charset::Utf32 { big_endian } => {
            if !bytes.len().is_multiple_of(4) {
                return None;
            }
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|unit| {
                    let unit = [unit[0], unit[1], unit[2], unit[3]];
                    char::from_u32(if big_endian {
                        u32::from_be_bytes(unit)
                    } else {
                        u32::from_le_bytes(unit)
                    })
                })
                .collect()
        }
        Charset::Encoding(encoding) => encoding
            .decode_without_bom_handling_and_without_replacement(bytes)
            .map(|text| text.into_owned()),
    }
}

/// charlock_holmes' check for binary content, which upstream never runs the detector on.
fn looks_binary(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"%!PS-Adobe-") {
        return false;
    }
    if bytes.starts_with(b"\x89PNG\x0d\x0a\x1a\x0a")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || bytes.starts_with(b"%PDF-")
    {
        return true;
    }
    if bytes.starts_with(&[0x00, 0x00, 0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe, 0x00, 0x00])
    {
        return false;
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return true;
    }
    if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe]) {
        return false;
    }
    bytes[..bytes.len().min(1024 * 1024)].contains(&0)
}

fn bom_charset(bytes: &[u8]) -> Option<Charset> {
    if bytes.starts_with(&[0x00, 0x00, 0xfe, 0xff]) {
        Some(Charset::Utf32 { big_endian: true })
    } else if bytes.starts_with(&[0xff, 0xfe, 0x00, 0x00]) {
        Some(Charset::Utf32 { big_endian: false })
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        Some(Charset::Encoding(encoding_rs::UTF_16BE))
    } else if bytes.starts_with(&[0xff, 0xfe]) {
        Some(Charset::Encoding(encoding_rs::UTF_16LE))
    } else if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        Some(Charset::Encoding(encoding_rs::UTF_8))
    } else {
        None
    }
}

/// chardetng's guess. `tld` is the page host's rightmost label, which it uses to break ties.
fn detected_charset(bytes: &[u8], tld: Option<&str>) -> Charset {
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    detector.feed(bytes, true);
    Charset::Encoding(detector.guess(tld.map(str::as_bytes), Utf8Detection::Allow))
}

/// The host's rightmost DNS label, lowercase ASCII as chardetng requires, if the URL has one.
fn top_level_domain(url: &str) -> Option<String> {
    let uri = Uri::parse_str(url).ok()?;
    let label = uri
        .host()?
        .trim_end_matches('.')
        .rsplit('.')
        .next()?
        .to_ascii_lowercase();
    (!label.is_empty()
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
    .then_some(label)
}

fn meta_charset(bytes: &[u8]) -> Option<String> {
    let prefix = &bytes[..bytes.len().min(1024)];
    let ascii: String = prefix
        .iter()
        .map(|byte| char::from(byte.to_ascii_lowercase()))
        .collect();
    let mut tail = ascii.as_str();

    while let Some(position) = tail.find("<meta") {
        let before = &tail[..position];
        let inside_comment = before.rfind("<!--") > before.rfind("-->");
        tail = &tail[position + "<meta".len()..];
        if inside_comment {
            if let Some(end) = tail.find("-->") {
                tail = &tail[end + 3..];
            }
            continue;
        }
        if !tail.chars().next().is_some_and(|character| {
            character.is_ascii_whitespace() || matches!(character, '/' | '>')
        }) {
            continue;
        }
        let tag = tail.split_once('>').map_or(tail, |(tag, _)| tag);
        let Some(position) = tag.find("charset") else {
            continue;
        };
        let after_equals = tag[position + "charset".len()..]
            .trim_start_matches(|character: char| character.is_ascii_whitespace());
        let Some(after_equals) = after_equals.strip_prefix('=') else {
            continue;
        };
        let value = after_equals
            .trim_start_matches(|character: char| character.is_ascii_whitespace())
            .trim_start_matches(['\'', '"'])
            .split(|character: char| {
                character.is_ascii_whitespace() || matches!(character, '\'' | '"' | ';' | '>' | '/')
            })
            .next()
            .unwrap_or_default();
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    None
}

/// Turns the fetched page into text. Upstream asks ICU (through charlock_holmes) first and keeps its
/// guess when ICU is more than 60% sure; chardetng gives no confidence, so this follows browsers'
/// order instead: a byte order mark, valid UTF-8, the charset the server or the page declares, then
/// chardetng. Results can differ from upstream's only for legacy-encoded pages that declare nothing
/// or declare the wrong charset.
fn decode_html(bytes: &[u8], html_charset: Option<&str>, tld: Option<&str>) -> String {
    let text = !looks_binary(bytes);
    if let Some(decoded) = bom_charset(bytes).and_then(|charset| decode(bytes, charset)) {
        return decoded;
    }
    if text {
        if let Ok(decoded) = std::str::from_utf8(bytes) {
            if !decoded.is_ascii() {
                return decoded.to_owned();
            }
        }
    }

    let declared = [
        html_charset
            .filter(|name| ruby_recognizes_encoding(name))
            .and_then(charset_for_name),
        meta_charset(bytes).and_then(|name| charset_for_name(&name)),
    ];
    declared
        .into_iter()
        .flatten()
        .chain(text.then(|| detected_charset(bytes, tld)))
        .find_map(|charset| decode(bytes, charset))
        .unwrap_or_else(|| bytes_as_chars(bytes))
}

pub(crate) fn ruby_to_s(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => ruby_inspect(other),
    }
}

fn ruby_inspect(value: &Value) -> String {
    match value {
        Value::Null => "nil".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => ruby_number(number),
        Value::String(text) => ruby_string_inspect(text),
        Value::Array(items) => {
            let rendered: Vec<String> = items.iter().map(ruby_inspect).collect();

            format!("[{}]", rendered.join(", "))
        }
        Value::Object(entries) => {
            let rendered: Vec<String> = entries
                .iter()
                .map(|(key, value)| {
                    format!("{} => {}", ruby_string_inspect(key), ruby_inspect(value))
                })
                .collect();

            format!("{{{}}}", rendered.join(", "))
        }
    }
}

fn ruby_number(number: &serde_json::Number) -> String {
    if number.is_f64() {
        let value = number.as_f64().expect("is_f64");

        if value.fract() == 0.0 && value.is_finite() {
            return format!("{value:.1}");
        }

        return value.to_string();
    }

    number.to_string()
}

fn ruby_string_inspect(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');

    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '\u{b}' => out.push_str("\\v"),
            '\u{8}' => out.push_str("\\b"),
            '\u{7}' => out.push_str("\\a"),
            '\u{1b}' => out.push_str("\\e"),
            '\0' => out.push_str("\\0"),
            other if (other as u32) < 0x20 || other as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02X}", other as u32));
            }
            other => out.push(other),
        }
    }

    out.push('"');
    out
}

#[derive(Debug, Clone)]
pub struct StructuredData {
    json: Value,
}

impl StructuredData {
    pub fn parse(data: &str) -> Result<Self, serde_json::Error> {
        let root: Value = serde_json::from_str(data)?;

        let candidates = match root {
            Value::Array(items) => items,
            other => vec![other],
        };

        let json = candidates
            .into_iter()
            .filter(|item| !item.is_null())
            .find(|item| {
                item.get("@type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| SUPPORTED_TYPES.contains(&kind))
            })
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));

        Ok(StructuredData { json })
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.json.get(key).filter(|value| !value.is_null())
    }

    pub fn valid(&self) -> bool {
        self.json
            .as_object()
            .is_some_and(|object| !object.is_empty())
    }

    fn first_of_hash(value: Option<&Value>) -> Option<&Value> {
        let value = value?;

        match value {
            Value::Array(_) => {
                fn flatten<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
                    match value {
                        Value::Array(items) => items.iter().for_each(|item| flatten(item, out)),
                        other => out.push(other),
                    }
                }

                let mut flat = Vec::new();
                flatten(value, &mut flat);

                flat.into_iter().find(|item| item.is_object())
            }
            other => Some(other),
        }
    }

    fn object_member(&self, key: &str) -> &Value {
        static EMPTY: Value = Value::Null;

        Self::first_of_hash(self.get(key))
            .filter(|value| value.is_object())
            .unwrap_or(&EMPTY)
    }

    fn text_or_language_tagged_string(value: Option<&Value>) -> Option<&Value> {
        let value = value?;

        if value.is_object()
            && value.get("@value").is_some_and(truthy)
            && value.get("@language").is_some_and(truthy)
        {
            return value.get("@value");
        }

        Some(value)
    }

    pub fn headline(&self) -> Option<&Value> {
        Self::text_or_language_tagged_string(self.get("headline"))
    }

    pub fn description(&self) -> Option<&Value> {
        Self::text_or_language_tagged_string(self.get("description"))
    }

    pub fn language(&self) -> Option<&Value> {
        let mut lang = self.get("inLanguage")?;

        if let Value::Array(items) = lang {
            lang = items.first()?;
        }

        if lang.is_object() {
            return lang
                .get("alternateName")
                .filter(|value| truthy(value))
                .or_else(|| lang.get("name"));
        }

        Some(lang)
    }

    pub fn kind(&self) -> Option<&Value> {
        self.get("@type")
    }

    pub fn image(&self) -> Option<&Value> {
        let object = Self::first_of_hash(self.get("image"))?;

        if object.is_object() {
            return object.get("url");
        }

        Some(object)
    }

    pub fn date_published(&self) -> Option<&Value> {
        self.get("datePublished")
    }

    pub fn date_modified(&self) -> Option<&Value> {
        self.get("dateModified")
    }

    pub fn author_name(&self) -> Option<String> {
        let name = self.object_member("author").get("name")?;

        if name.is_array() {
            fn render(value: &Value, out: &mut Vec<String>) {
                match value {
                    Value::Array(items) => items.iter().for_each(|item| render(item, out)),
                    other => out.push(ruby_to_s(other)),
                }
            }

            let mut parts = Vec::new();
            render(name, &mut parts);

            return Some(parts.join(", "));
        }

        Some(ruby_to_s(name))
    }

    pub fn author_url(&self) -> Option<&Value> {
        self.object_member("author").get("url")
    }

    pub fn publisher_name(&self) -> Option<&Value> {
        self.object_member("publisher").get("name")
    }

    pub fn publisher_logo(&self) -> Option<&Value> {
        self.object_member("publisher").get("logo")?.get("url")
    }
}

pub trait Context {
    fn supported_locales(&self) -> &HashSet<String>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SupportedLocales {
    pub locales: HashSet<String>,
}

impl SupportedLocales {
    pub fn new(locales: impl IntoIterator<Item = String>) -> Self {
        Self {
            locales: locales.into_iter().collect(),
        }
    }

    /// `I18n.available_locales`, built once.
    pub fn available() -> &'static Self {
        static AVAILABLE: std::sync::LazyLock<SupportedLocales> = std::sync::LazyLock::new(|| {
            SupportedLocales::new(
                crate::config::i18n::AVAILABLE_LOCALES
                    .iter()
                    .map(|locale| (*locale).to_owned()),
            )
        });
        &AVAILABLE
    }
}

impl Context for SupportedLocales {
    fn supported_locales(&self) -> &HashSet<String> {
        &self.locales
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewCardAttributes {
    pub title: String,
    pub description: String,
    pub image_remote_url: Option<String>,
    pub image_description: String,
    pub kind: &'static str,
    pub link_type: &'static str,
    pub width: String,
    pub height: String,
    pub html: String,
    pub provider_name: String,
    pub provider_url: String,
    pub author_name: String,
    pub author_url: String,
    pub embed_url: String,
    pub language: Option<String>,
    pub published_at: Option<String>,
}

pub struct LinkDetailsExtractor<'a, C: Context> {
    original_url: Uri,
    document: Html,
    structured_data: Option<StructuredData>,
    context: &'a C,
}

impl<'a, C: Context> LinkDetailsExtractor<'a, C> {
    pub fn new(
        original_url: &str,
        html: &str,
        context: &'a C,
    ) -> Result<Self, crate::vendor::addressable_uri::Error> {
        let original_url = Uri::parse_str(original_url)?;
        let document = crate::vendor::html_parse::parse_document(html);

        let mut extractor = LinkDetailsExtractor {
            original_url,
            document,
            structured_data: None,
            context,
        };
        extractor.structured_data = extractor.find_structured_data();

        Ok(extractor)
    }

    pub fn new_bytes(
        original_url: &str,
        html: &[u8],
        html_charset: Option<&str>,
        context: &'a C,
    ) -> Result<Self, crate::vendor::addressable_uri::Error> {
        let html = decode_html(
            html,
            html_charset,
            top_level_domain(original_url).as_deref(),
        );
        Self::new(original_url, &html, context)
    }

    fn find_element(
        &self,
        name: &str,
        predicate: impl Fn(&scraper::node::Element) -> bool,
    ) -> Option<&scraper::node::Element> {
        self.document
            .tree
            .nodes()
            .filter_map(|node| node.value().as_element())
            .find(|element| element.name() == name && predicate(element))
    }

    fn attribute(element: &scraper::node::Element, name: &str) -> Option<String> {
        element.attr(name).map(str::to_owned)
    }

    fn link_tag(&self, name: &str) -> Option<String> {
        self.find_element("link", |element| {
            link_rel_include(element.attr("rel").unwrap_or_default(), name)
        })
        .and_then(|element| Self::attribute(element, "href"))
    }

    fn opengraph_tag(&self, name: &str) -> Option<String> {
        self.find_element("meta", |element| {
            casecmp(element.attr("property").unwrap_or_default(), name)
                || casecmp(element.attr("name").unwrap_or_default(), name)
        })
        .and_then(|element| Self::attribute(element, "content"))
    }

    fn meta_tag(&self, name: &str) -> Option<String> {
        self.find_element("meta", |element| {
            casecmp(element.attr("name").unwrap_or_default(), name)
        })
        .and_then(|element| Self::attribute(element, "content"))
    }

    fn head_title(&self) -> Option<String> {
        let head = self.document.tree.nodes().find(|node| {
            node.value()
                .as_element()
                .is_some_and(|e| e.name() == "head")
        })?;

        let title = head.children().find(|child| {
            child
                .value()
                .as_element()
                .is_some_and(|e| e.name() == "title")
        })?;

        Some(crate::vendor::html_parse::text_content(title))
    }

    fn root_lang(&self) -> Option<String> {
        self.document
            .tree
            .nodes()
            .filter_map(|node| node.value().as_element())
            .find(|element| element.name() == "html")
            .and_then(|element| Self::attribute(element, "lang"))
    }

    fn find_structured_data(&self) -> Option<StructuredData> {
        for node in self.document.tree.nodes() {
            let Some(element) = node.value().as_element() else {
                continue;
            };
            if element.name() != "script" || element.attr("type") != Some("application/ld+json") {
                continue;
            }

            let content = crate::vendor::html_parse::text_content(node);
            let json_ld = strip_cdata_junk(&content);

            if is_blank(&json_ld) {
                continue;
            }

            let decoded = html_entities::decode(&json_ld);

            let Ok(data) = StructuredData::parse(&decoded) else {
                continue;
            };

            if data.valid() {
                return Some(data);
            }
        }

        None
    }

    fn valid_url_or_nil(&self, value: Option<&str>, same_origin_only: bool) -> Option<String> {
        let value = value?;

        if is_blank(value) || value == "null" || value == "undefined" {
            return None;
        }

        let parsed = Uri::parse_str(value).ok()?;
        let url = self.original_url.join(&parsed).ok()?;

        let host = url.host().unwrap_or_default();
        if is_blank(host) {
            return None;
        }

        if !LINKABLE_SCHEMES.contains(&url.scheme().unwrap_or_default()) {
            return None;
        }

        if same_origin_only && url.host() != self.original_url.host() {
            return None;
        }

        Some(url.to_s())
    }

    fn host_to_url(value: Option<&str>) -> Option<String> {
        let value = value?;

        if is_blank(value) {
            return None;
        }

        if value.starts_with("http://") || value.starts_with("https://") {
            return Some(value.to_owned());
        }

        Some(format!("http://{value}"))
    }

    fn decoded(&self, structured: Option<&Value>, fallbacks: [Option<String>; 2]) -> String {
        let source = match structured {
            Some(value) => ruby_to_s(value),
            None => {
                let [first, second] = fallbacks;
                first.or(second).unwrap_or_default()
            }
        };

        html_entities::decode(&source)
    }

    pub fn title(&self) -> String {
        let value = self.decoded(
            self.structured_data
                .as_ref()
                .and_then(StructuredData::headline),
            [self.opengraph_tag("og:title"), self.head_title()],
        );

        crate::vendor::ruby_string::strip(&value).to_owned()
    }

    pub fn description(&self) -> String {
        self.decoded(
            self.structured_data
                .as_ref()
                .and_then(StructuredData::description),
            [
                self.opengraph_tag("og:description"),
                self.meta_tag("description"),
            ],
        )
    }

    pub fn published_at(&self) -> Option<String> {
        self.structured_data
            .as_ref()
            .and_then(StructuredData::date_published)
            .map(ruby_to_s)
            .or_else(|| self.opengraph_tag("article:published_time"))
    }

    pub fn image(&self) -> Option<String> {
        self.valid_url_or_nil(self.opengraph_tag("og:image").as_deref(), false)
    }

    pub fn image_alt(&self) -> Option<String> {
        self.opengraph_tag("og:image:alt")
    }

    pub fn canonical_url(&self) -> String {
        let candidate = self
            .link_tag("canonical")
            .or_else(|| self.opengraph_tag("og:url"));

        self.valid_url_or_nil(candidate.as_deref(), true)
            .unwrap_or_else(|| self.original_url.to_s())
    }

    pub fn provider_name(&self) -> String {
        self.decoded(
            self.structured_data
                .as_ref()
                .and_then(StructuredData::publisher_name),
            [self.opengraph_tag("og:site_name"), None],
        )
    }

    pub fn provider_url(&self) -> Option<String> {
        self.valid_url_or_nil(
            Self::host_to_url(self.opengraph_tag("og:site").as_deref()).as_deref(),
            false,
        )
    }

    pub fn author_name(&self) -> String {
        let structured = self
            .structured_data
            .as_ref()
            .and_then(StructuredData::author_name);

        let source = match structured {
            Some(text) => text,
            None => self
                .opengraph_tag("og:author")
                .or_else(|| self.opengraph_tag("og:author:username"))
                .unwrap_or_default(),
        };

        html_entities::decode(&source)
    }

    pub fn author_url(&self) -> Option<String> {
        self.structured_data
            .as_ref()
            .and_then(StructuredData::author_url)
            .map(ruby_to_s)
    }

    pub fn author_account(&self) -> Option<String> {
        self.opengraph_tag("fediverse:creator")
    }

    pub fn embed_url(&self) -> Option<String> {
        self.valid_url_or_nil(
            self.opengraph_tag("twitter:player:stream").as_deref(),
            false,
        )
    }

    pub fn language(&self) -> Option<String> {
        let candidate = self
            .structured_data
            .as_ref()
            .and_then(StructuredData::language)
            .map(ruby_to_s)
            .or_else(|| self.opengraph_tag("og:locale"))
            .or_else(|| self.root_lang())?;

        self.valid_locale_or_nil(&candidate)
    }

    fn valid_locale_or_nil(&self, value: &str) -> Option<String> {
        if is_blank(value) {
            return None;
        }

        let locales = self.context.supported_locales();
        if locales.contains(value) {
            return Some(value.to_owned());
        }

        let code = value.split(['_', '-']).next().unwrap_or_default();
        if code.is_empty() || !locales.contains(code) {
            return None;
        }

        Some(code.to_owned())
    }

    fn player_url(&self) -> Option<String> {
        self.valid_url_or_nil(self.opengraph_tag("twitter:player").as_deref(), false)
    }

    pub fn width(&self) -> Option<String> {
        self.opengraph_tag("twitter:player:width")
    }

    pub fn height(&self) -> Option<String> {
        self.opengraph_tag("twitter:player:height")
    }

    pub fn kind(&self) -> &'static str {
        match self.player_url().is_some_and(|url| !is_blank(&url)) {
            true => "video",
            false => "link",
        }
    }

    pub fn link_type(&self) -> &'static str {
        let news = self
            .structured_data
            .as_ref()
            .and_then(StructuredData::kind)
            .and_then(Value::as_str)
            == Some("NewsArticle");

        match news || self.opengraph_tag("og:type").as_deref() == Some("article") {
            true => "article",
            false => "unknown",
        }
    }

    pub fn html(&self) -> Option<String> {
        let player = self.player_url()?;

        if is_blank(&player) {
            return None;
        }

        Some(iframe_tag(
            &player,
            self.width().as_deref(),
            self.height().as_deref(),
        ))
    }

    pub fn icon(&self) -> Option<String> {
        let candidate = self
            .structured_data
            .as_ref()
            .and_then(StructuredData::publisher_logo)
            .map(ruby_to_s)
            .or_else(|| self.link_tag("apple-touch-icon"))
            .or_else(|| self.link_tag("icon"));

        self.valid_url_or_nil(candidate.as_deref(), false)
    }

    pub fn to_preview_card_attributes(&self) -> PreviewCardAttributes {
        PreviewCardAttributes {
            title: self.title(),
            description: self.description(),
            image_remote_url: self.image(),
            image_description: self.image_alt().unwrap_or_default(),
            kind: self.kind(),
            link_type: self.link_type(),
            width: self.width().unwrap_or_else(|| "0".to_owned()),
            height: self.height().unwrap_or_else(|| "0".to_owned()),
            html: self.html().unwrap_or_default(),
            provider_name: self.provider_name(),
            provider_url: self.provider_url().unwrap_or_default(),
            author_name: self.author_name(),
            author_url: self.author_url().unwrap_or_default(),
            embed_url: self.embed_url().unwrap_or_default(),
            language: self.language(),
            published_at: self.published_at().filter(|value| !is_blank(value)),
        }
    }
}

fn strip_cdata_junk(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut first = true;

    for line in content.split('\n') {
        if !first {
            out.push('\n');
        }
        first = false;

        let trimmed = line.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\u{b}');
        let is_junk = matches!(
            strip_marker(trimmed),
            Some(Marker::BlockOpen | Marker::LineOpen | Marker::BlockClose | Marker::LineClose)
        );

        if !is_junk {
            out.push_str(line);
        }
    }

    out
}

enum Marker {
    BlockOpen,
    LineOpen,
    BlockClose,
    LineClose,
}

fn strip_marker(line: &str) -> Option<Marker> {
    let squished: String = line.chars().filter(|c| !c.is_whitespace()).collect();

    match squished.as_str() {
        "/*<![CDATA[*/" => Some(Marker::BlockOpen),
        "//<![CDATA[" => Some(Marker::LineOpen),
        "/*]]>*/" => Some(Marker::BlockClose),
        "//]]>" => Some(Marker::LineClose),
        _ => None,
    }
}

fn iframe_tag(src: &str, width: Option<&str>, height: Option<&str>) -> String {
    let mut out = String::from("<iframe");

    let mut push = |name: &str, value: &str| {
        out.push_str(&format!(" {name}=\"{}\"", escape_once_html(value)));
    };

    push("src", src);
    if let Some(width) = width {
        push("width", width);
    }
    if let Some(height) = height {
        push("height", height);
    }
    push("allowfullscreen", "allowfullscreen");
    push("allowtransparency", "true");
    push("scrolling", "no");
    push("frameborder", "0");

    out.push_str("></iframe>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestContext {
        locales: HashSet<String>,
    }

    impl TestContext {
        fn new() -> Self {
            TestContext {
                locales: ["en", "ja", "de", "zh-CN"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
            }
        }
    }

    impl Context for TestContext {
        fn supported_locales(&self) -> &HashSet<String> {
            &self.locales
        }
    }

    fn extract<'a>(html: &str, context: &'a TestContext) -> LinkDetailsExtractor<'a, TestContext> {
        LinkDetailsExtractor::new("https://example.com/dog.html?tracking=123", html, context)
            .expect("the original url parses")
    }

    #[test]
    fn ruby_inspect_matches_the_measured_formats() {
        assert_eq!(
            ruby_to_s(&serde_json::json!({"@value": "v"})),
            r#"{"@value" => "v"}"#
        );
        assert_eq!(
            ruby_to_s(&serde_json::json!({"a": {"b": [1, null, true]}})),
            r#"{"a" => {"b" => [1, nil, true]}}"#
        );
        assert_eq!(ruby_to_s(&serde_json::json!(["a", "b"])), r#"["a", "b"]"#);
        assert_eq!(ruby_to_s(&serde_json::json!(1.5)), "1.5");
        assert_eq!(ruby_to_s(&serde_json::json!(true)), "true");
        assert_eq!(ruby_to_s(&serde_json::json!("plain")), "plain");
        assert_eq!(
            ruby_to_s(&serde_json::json!({"a": "q\"uote"})),
            r#"{"a" => "q\"uote"}"#
        );
    }

    #[test]
    fn hostile_json_ld_no_longer_crashes() {
        let context = TestContext::new();

        for json in [
            "1",
            "[1]",
            "[1,2]",
            "[true]",
            "[[]]",
            r#"[1,{"@type":"NewsArticle","headline":"after"}]"#,
            r#"{"@type":"NewsArticle","author":123}"#,
            r#"{"@type":"NewsArticle","publisher":123}"#,
            r#"{"@type":"NewsArticle","publisher":{"logo":"x"}}"#,
        ] {
            let html = format!(
                r#"<!doctype html><html><head><script type="application/ld+json">{json}</script></head></html>"#
            );
            let extractor = extract(&html, &context);

            let _ = extractor.to_preview_card_attributes();
            let _ = extractor.icon();
        }
    }

    #[test]
    fn a_bad_element_does_not_hide_a_good_one() {
        let context = TestContext::new();
        let html = r#"<!doctype html><html><head><script type="application/ld+json">[1,{"@type":"NewsArticle","headline":"after"}]</script></head></html>"#;

        assert_eq!(extract(html, &context).title(), "after");
    }

    #[test]
    fn icon_reads_the_publisher_logo() {
        let context = TestContext::new();
        let html = r#"<!doctype html><html><head><script type="application/ld+json">{"@type":"NewsArticle","publisher":{"logo":{"url":"https://l.example/l.png"}}}</script></head></html>"#;

        assert_eq!(
            extract(html, &context).icon().as_deref(),
            Some("https://l.example/l.png")
        );
    }

    #[test]
    fn invalid_meta_charset_falls_back_instead_of_crashing() {
        let context = TestContext::new();
        let html = b"<!doctype html><meta charset=us-ascii><title>caf\xe9</title>";
        let extractor =
            LinkDetailsExtractor::new_bytes("https://example.com", html, None, &context).unwrap();

        assert_eq!(extractor.title(), "caf\u{e9}");
    }

    #[test]
    fn metadata_in_the_body_is_still_found() {
        let context = TestContext::new();
        let html = r#"<!doctype html><html><head><title>T</title></head><body><meta property="og:title" content="FROM BODY"></body></html>"#;

        assert_eq!(extract(html, &context).title(), "FROM BODY");
    }

    #[test]
    fn a_cross_origin_canonical_is_rejected() {
        let context = TestContext::new();

        for href in [
            "https://different.example.net/dog.html",
            "//evil.example/x",
            "javascript:alert(1)",
            "null",
            "undefined",
            "",
        ] {
            let html = format!("<!doctype html><link rel='canonical' href='{href}'>");
            assert_eq!(
                extract(&html, &context).canonical_url(),
                "https://example.com/dog.html?tracking=123",
                "{href}"
            );
        }

        let html = "<!doctype html><link rel='canonical' href='https://example.com/dog.html'>";
        assert_eq!(
            extract(html, &context).canonical_url(),
            "https://example.com/dog.html"
        );
    }

    #[test]
    fn the_iframe_renders_rails_boolean_attributes() {
        assert_eq!(
            iframe_tag("https://example.com/p?a=1&b=2", Some("480"), Some("270")),
            "<iframe src=\"https://example.com/p?a=1&amp;b=2\" width=\"480\" height=\"270\" \
             allowfullscreen=\"allowfullscreen\" allowtransparency=\"true\" scrolling=\"no\" \
             frameborder=\"0\"></iframe>"
        );
        assert!(!iframe_tag("x", None, None).contains("width"));
    }

    #[test]
    fn locales_are_matched_case_sensitively_and_stripped_of_region() {
        let context = TestContext::new();

        for (lang, expected) in [
            ("en", Some("en")),
            ("en-GB", Some("en")),
            ("en_GB", Some("en")),
            ("ja-JP", Some("ja")),
            ("EN", None),
            ("zz", None),
            ("-", None),
            ("", None),
        ] {
            let html = format!("<!doctype html><meta property=\"og:locale\" content=\"{lang}\">");
            assert_eq!(
                extract(&html, &context).language().as_deref(),
                expected,
                "{lang}"
            );
        }
    }
}
