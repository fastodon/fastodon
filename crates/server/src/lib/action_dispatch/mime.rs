use crate::vendor::ruby_string::is_blank;
use std::sync::OnceLock;

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MimeType {
    pub string: String,
    pub symbol: Option<String>,
    pub synonyms: Vec<String>,
}

impl MimeType {
    pub fn new(string: &str) -> Self {
        Self {
            string: string.to_owned(),
            symbol: None,
            synonyms: Vec::new(),
        }
    }

    pub fn ref_name(&self) -> String {
        self.symbol.clone().unwrap_or_else(|| self.string.clone())
    }

    pub fn is_all(&self) -> bool {
        self.string == "*/*"
    }

    pub fn matches(&self, needle: &str) -> bool {
        self.synonyms.iter().any(|value| value.contains(needle)) || self.string.contains(needle)
    }

    pub fn equivalent(&self, other: &Self) -> bool {
        if self.string == other.string || self.synonyms.contains(&other.string) {
            return true;
        }
        if self.symbol == other.symbol {
            return true;
        }
        match &other.symbol {
            Some(symbol) => self.synonyms.iter().any(|value| value == symbol),
            None => false,
        }
    }
}

struct Registration {
    string: &'static str,
    symbol: &'static str,
    synonyms: &'static [&'static str],
    extensions: &'static [&'static str],
}

const REGISTRATIONS: &[Registration] = &[
    Registration {
        string: "text/html",
        symbol: "html",
        synonyms: &["application/xhtml+xml"],
        extensions: &["xhtml"],
    },
    Registration {
        string: "text/plain",
        symbol: "text",
        synonyms: &[],
        extensions: &["txt"],
    },
    Registration {
        string: "text/javascript",
        symbol: "js",
        synonyms: &["application/javascript", "application/x-javascript"],
        extensions: &[],
    },
    Registration {
        string: "text/css",
        symbol: "css",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "text/calendar",
        symbol: "ics",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "text/csv",
        symbol: "csv",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "text/vcard",
        symbol: "vcf",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "text/vtt",
        symbol: "vtt",
        synonyms: &[],
        extensions: &["vtt"],
    },
    Registration {
        string: "text/markdown",
        symbol: "md",
        synonyms: &[],
        extensions: &["md", "markdown"],
    },
    Registration {
        string: "image/png",
        symbol: "png",
        synonyms: &[],
        extensions: &["png"],
    },
    Registration {
        string: "image/jpeg",
        symbol: "jpeg",
        synonyms: &[],
        extensions: &["jpg", "jpeg", "jpe", "pjpeg"],
    },
    Registration {
        string: "image/gif",
        symbol: "gif",
        synonyms: &[],
        extensions: &["gif"],
    },
    Registration {
        string: "image/bmp",
        symbol: "bmp",
        synonyms: &[],
        extensions: &["bmp"],
    },
    Registration {
        string: "image/tiff",
        symbol: "tiff",
        synonyms: &[],
        extensions: &["tif", "tiff"],
    },
    Registration {
        string: "image/svg+xml",
        symbol: "svg",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "image/webp",
        symbol: "webp",
        synonyms: &[],
        extensions: &["webp"],
    },
    Registration {
        string: "video/mpeg",
        symbol: "mpeg",
        synonyms: &[],
        extensions: &["mpg", "mpeg", "mpe"],
    },
    Registration {
        string: "audio/mpeg",
        symbol: "mp3",
        synonyms: &[],
        extensions: &["mp1", "mp2", "mp3"],
    },
    Registration {
        string: "audio/ogg",
        symbol: "ogg",
        synonyms: &[],
        extensions: &["oga", "ogg", "spx", "opus"],
    },
    Registration {
        string: "audio/aac",
        symbol: "m4a",
        synonyms: &["audio/mp4"],
        extensions: &["m4a", "mpg4", "aac"],
    },
    Registration {
        string: "video/webm",
        symbol: "webm",
        synonyms: &[],
        extensions: &["webm"],
    },
    Registration {
        string: "video/mp4",
        symbol: "mp4",
        synonyms: &[],
        extensions: &["mp4", "m4v"],
    },
    Registration {
        string: "font/otf",
        symbol: "otf",
        synonyms: &[],
        extensions: &["otf"],
    },
    Registration {
        string: "font/ttf",
        symbol: "ttf",
        synonyms: &[],
        extensions: &["ttf"],
    },
    Registration {
        string: "font/woff",
        symbol: "woff",
        synonyms: &[],
        extensions: &["woff"],
    },
    Registration {
        string: "font/woff2",
        symbol: "woff2",
        synonyms: &[],
        extensions: &["woff2"],
    },
    Registration {
        string: "application/xml",
        symbol: "xml",
        synonyms: &["text/xml", "application/x-xml"],
        extensions: &[],
    },
    Registration {
        string: "application/rss+xml",
        symbol: "rss",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "application/atom+xml",
        symbol: "atom",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "application/x-yaml",
        symbol: "yaml",
        synonyms: &["text/yaml"],
        extensions: &["yml", "yaml"],
    },
    Registration {
        string: "multipart/form-data",
        symbol: "multipart_form",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "application/x-www-form-urlencoded",
        symbol: "url_encoded_form",
        synonyms: &[],
        extensions: &[],
    },
    Registration {
        string: "application/json",
        symbol: "json",
        synonyms: &[
            "text/x-json",
            "application/jsonrequest",
            "application/problem+json",
        ],
        extensions: &[],
    },
    Registration {
        string: "application/pdf",
        symbol: "pdf",
        synonyms: &[],
        extensions: &["pdf"],
    },
    Registration {
        string: "application/zip",
        symbol: "zip",
        synonyms: &[],
        extensions: &["zip"],
    },
    Registration {
        string: "application/gzip",
        symbol: "gzip",
        synonyms: &["application/x-gzip"],
        extensions: &["gz"],
    },
    Registration {
        string: "application/json",
        symbol: "json",
        synonyms: &[
            "text/x-json",
            "application/jsonrequest",
            "application/jrd+json",
            "application/activity+json",
            "application/ld+json",
        ],
        extensions: &[],
    },
    Registration {
        string: "text/xml",
        symbol: "xml",
        synonyms: &[
            "application/xml",
            "application/atom+xml",
            "application/xrd+xml",
        ],
        extensions: &[],
    },
];

pub struct Registry {
    pub set: Vec<MimeType>,
    lookup: Vec<(String, usize)>,
    extensions: Vec<(String, usize)>,
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut set = Vec::with_capacity(REGISTRATIONS.len());
        let mut lookup: Vec<(String, usize)> = Vec::new();
        let mut extensions: Vec<(String, usize)> = Vec::new();
        for registration in REGISTRATIONS {
            let index = set.len();
            set.push(MimeType {
                string: registration.string.to_owned(),
                symbol: Some(registration.symbol.to_owned()),
                synonyms: registration
                    .synonyms
                    .iter()
                    .map(|value| (*value).to_owned())
                    .collect(),
            });
            let insert = |table: &mut Vec<(String, usize)>, key: &str| match table
                .iter_mut()
                .find(|(existing, _)| existing == key)
            {
                Some(entry) => entry.1 = index,
                None => table.push((key.to_owned(), index)),
            };
            insert(&mut lookup, registration.string);
            for synonym in registration.synonyms {
                insert(&mut lookup, synonym);
            }
            insert(&mut extensions, registration.symbol);
            for extension in registration.extensions {
                insert(&mut extensions, extension);
            }
        }
        Registry {
            set,
            lookup,
            extensions,
        }
    })
}

pub fn set() -> &'static [MimeType] {
    &registry().set
}

pub fn registered(string: &str) -> Option<&'static MimeType> {
    let registry = registry();
    registry
        .lookup
        .iter()
        .find(|(key, _)| key == string)
        .map(|(_, index)| &registry.set[*index])
}

pub fn lookup(string: &str) -> MimeType {
    if let Some(found) = registered(string) {
        return found.clone();
    }
    let base = string.split(';').next().unwrap_or(string).trim_end();
    match registered(base) {
        Some(found) => found.clone(),
        None => MimeType::new(base),
    }
}

pub fn by_extension(extension: &str) -> Option<&'static MimeType> {
    let registry = registry();
    registry
        .extensions
        .iter()
        .find(|(key, _)| key == extension)
        .map(|(_, index)| &registry.set[*index])
}

pub fn all() -> MimeType {
    MimeType::new("*/*")
}

pub fn null() -> MimeType {
    MimeType::new("")
}

pub fn json() -> MimeType {
    by_extension("json").cloned().expect("json is registered")
}

pub fn html() -> MimeType {
    by_extension("html").cloned().expect("html is registered")
}

fn parameter_separator() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(";\\s*q=\"?").expect("valid pattern"))
}

fn accept_header_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new("[^,\\s\"](?:[^,\"]|\"[^\"]*\")*").expect("valid pattern"))
}

fn trailing_star(accept_header: &str) -> Option<Vec<MimeType>> {
    let media = if accept_header.starts_with("text/*") {
        "text"
    } else if accept_header.starts_with("application/*") {
        "application"
    } else {
        return None;
    };
    Some(
        set()
            .iter()
            .filter(|mime| mime.matches(media))
            .cloned()
            .collect(),
    )
}

#[derive(Debug, Clone)]
struct AcceptItem {
    index: usize,
    name: String,
    q: i64,
}

impl AcceptItem {
    fn new(index: usize, name: String, q: Option<&str>) -> Self {
        let quality = match q {
            Some(value) => crate::vendor::ruby_coerce::to_f(value),
            None if name == "*/*" => 0.0,
            None => 1.0,
        };
        Self {
            index,
            name,
            q: (quality * 100.0) as i64,
        }
    }
}

pub fn parse(accept_header: &str) -> Vec<MimeType> {
    if !accept_header.contains(',') {
        let header = match parameter_separator().find(accept_header) {
            Some(found) => accept_header[..found.start()].trim(),
            None => accept_header,
        };
        if is_blank(header) {
            return Vec::new();
        }
        return trailing_star(header).unwrap_or_else(|| vec![lookup(header)]);
    }

    let mut list: Vec<AcceptItem> = Vec::new();
    let mut index = 0;
    for entry in accept_header_pattern().find_iter(accept_header) {
        let entry = entry.as_str();
        let mut pieces = parameter_separator().splitn(entry, 2);
        let Some(params) = pieces.next() else {
            continue;
        };
        let quality = pieces.next();
        let params = params.trim();
        if params.is_empty() {
            continue;
        }
        let names = match trailing_star(params) {
            Some(types) => types.into_iter().map(|mime| mime.string).collect(),
            None => vec![params.to_owned()],
        };
        for name in names {
            list.push(AcceptItem::new(index, name, quality));
            index += 1;
        }
    }
    sort_accept_list(list)
}

fn sort_accept_list(mut list: Vec<AcceptItem>) -> Vec<MimeType> {
    list.sort_by(|a, b| b.q.cmp(&a.q).then(a.index.cmp(&b.index)));

    let xml_string = by_extension("xml")
        .map(|mime| mime.string.clone())
        .unwrap_or_default();
    let text_xml_index = list.iter().position(|item| item.name == "text/xml");
    let mut app_xml_index = list.iter().position(|item| item.name == xml_string);

    match (text_xml_index, app_xml_index) {
        (Some(text_index), Some(app_index)) => {
            let quality = list[text_index].q.max(list[app_index].q);
            list[app_index].q = quality;
            let (app_index, text_index) = if app_index > text_index {
                list.swap(app_index, text_index);
                (text_index, app_index)
            } else {
                (app_index, text_index)
            };
            list.remove(text_index);
            app_xml_index = Some(app_index);
        }
        (Some(text_index), None) => {
            list[text_index].name = xml_string;
        }
        _ => {}
    }

    if let Some(mut app_index) = app_xml_index {
        if app_index < list.len() {
            let app_quality = list[app_index].q;
            let mut index = app_index;
            while index < list.len() {
                if list[index].q < app_quality {
                    break;
                }
                if list[index].name.ends_with("+xml") {
                    list.swap(app_index, index);
                    app_index = index;
                }
                index += 1;
            }
        }
    }

    let mut types: Vec<MimeType> = Vec::with_capacity(list.len());
    for item in list {
        let mime = lookup(&item.name);
        if !types.contains(&mime) {
            types.push(mime);
        }
    }
    types
}

#[derive(Debug, Clone, Default)]
pub struct Negotiation<'a> {
    pub route_format: Option<&'a str>,
    pub accept: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub xhr: bool,
    pub path: &'a str,
}

impl<'a> Negotiation<'a> {
    pub fn from_headers(
        headers: &'a axum::http::HeaderMap,
        path: &'a str,
        route_format: Option<&'a str>,
    ) -> Self {
        let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
        Self {
            route_format,
            accept: header("accept"),
            content_type: header("content-type"),
            xhr: is_xhr(header("x-requested-with")),
            path,
        }
    }
}

pub fn is_xhr(requested_with: Option<&str>) -> bool {
    requested_with
        .is_some_and(|value| crate::vendor::ruby_string::downcase(value).contains("xmlhttprequest"))
}

fn browser_like_accepts() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(",\\s*\\*/\\*|\\*/\\*\\s*,").expect("valid pattern"))
}

fn browser_like(accept: &str) -> bool {
    browser_like_accepts().is_match(accept)
}

fn content_mime_type(content_type: Option<&str>) -> Option<MimeType> {
    let value = content_type?;
    let head = value.split([',', ';']).next().unwrap_or("");
    if head.is_empty() {
        return None;
    }
    Some(lookup(&crate::vendor::ruby_string::downcase(head.trim())))
}

fn format_from_path_extension(path: &str) -> Option<MimeType> {
    let position = path.rfind('.')?;
    let extension = &path[position + 1..];
    if extension.is_empty() || !extension.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    by_extension(extension).cloned()
}

pub fn formats(negotiation: &Negotiation<'_>) -> Vec<MimeType> {
    let accept = negotiation.accept.unwrap_or("");
    let valid_accept_header = (negotiation.xhr
        && (!is_blank(accept) || content_mime_type(negotiation.content_type).is_some()))
        || (!is_blank(accept) && !browser_like(accept));

    let mut list = if let Some(format) = negotiation.route_format {
        by_extension(format).cloned().into_iter().collect()
    } else if valid_accept_header {
        let header = accept.trim();
        if header.is_empty() {
            content_mime_type(negotiation.content_type)
                .into_iter()
                .collect()
        } else {
            parse(header)
        }
    } else if let Some(format) = format_from_path_extension(negotiation.path) {
        vec![format]
    } else if negotiation.xhr {
        by_extension("js").cloned().into_iter().collect()
    } else {
        vec![html()]
    };

    list.retain(|mime| mime.symbol.is_some() || mime.ref_name() == "*/*");
    list
}

pub fn negotiate_mime(formats: &[MimeType], order: &[MimeType]) -> Option<MimeType> {
    for priority in formats {
        if priority.equivalent(&all()) {
            return order.first().cloned();
        }
        if order.iter().any(|mime| mime.equivalent(priority)) {
            return Some(priority.clone());
        }
    }
    if order.iter().any(MimeType::is_all) {
        return Some(formats.first().cloned().unwrap_or_else(null));
    }
    None
}

pub fn respond_to(negotiation: &Negotiation<'_>, order: &[MimeType]) -> Option<MimeType> {
    negotiate_mime(&formats(negotiation), order)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mastodons_initializer_wins_the_json_and_xml_lookups() {
        assert_eq!(json().string, "application/json");
        assert_eq!(
            lookup("application/activity+json").symbol.as_deref(),
            Some("json")
        );
        assert_eq!(
            lookup("application/ld+json").symbol.as_deref(),
            Some("json")
        );
        assert_eq!(
            by_extension("xml").map(|mime| mime.string.as_str()),
            Some("text/xml")
        );
        assert_eq!(lookup("application/xrd+xml").symbol.as_deref(), Some("xml"));
        assert_eq!(lookup("application/octet-stream").symbol, None);
        assert_eq!(
            lookup("application/json; charset=utf-8").symbol.as_deref(),
            Some("json")
        );
    }

    #[test]
    fn accept_headers_parse_and_sort_the_way_rails_does() {
        assert_eq!(
            parse("application/json").first().map(MimeType::ref_name),
            Some("json".to_owned())
        );
        assert_eq!(parse("application/json;q=0.5").len(), 1);
        let browser = parse("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8");
        assert_eq!(
            browser.first().map(MimeType::ref_name),
            Some("html".to_owned())
        );
        assert_eq!(
            browser.last().map(|mime| mime.string.clone()),
            Some("*/*".to_owned())
        );
        let weighted = parse("text/plain;q=0.5,application/json;q=0.9");
        assert_eq!(
            weighted.first().map(MimeType::ref_name),
            Some("json".to_owned())
        );
        assert!(parse("   ").is_empty());
    }

    #[test]
    fn a_json_only_respond_to_needs_a_deliberate_json_accept() {
        let order = [json()];
        let negotiate = |accept: Option<&str>| {
            respond_to(
                &Negotiation {
                    accept,
                    path: "/api/fasp/registration",
                    ..Negotiation::default()
                },
                &order,
            )
        };
        assert_eq!(
            negotiate(Some("application/json")).map(|m| m.ref_name()),
            Some("json".to_owned())
        );
        assert_eq!(
            negotiate(Some("*/*")).map(|m| m.ref_name()),
            Some("json".to_owned())
        );
        assert_eq!(negotiate(None), None);
        assert_eq!(negotiate(Some("text/html")), None);
        assert_eq!(negotiate(Some("text/html,application/xhtml+xml,*/*")), None);
    }

    #[test]
    fn the_route_format_and_the_path_extension_beat_the_accept_header() {
        assert_eq!(
            formats(&Negotiation {
                route_format: Some("json"),
                accept: Some("text/html"),
                path: "/x.json",
                ..Negotiation::default()
            })
            .first()
            .map(MimeType::ref_name),
            Some("json".to_owned())
        );
        assert_eq!(
            formats(&Negotiation {
                path: "/x.rss",
                ..Negotiation::default()
            })
            .first()
            .map(MimeType::ref_name),
            Some("rss".to_owned())
        );
        assert_eq!(
            formats(&Negotiation {
                path: "/x",
                ..Negotiation::default()
            })
            .first()
            .map(MimeType::ref_name),
            Some("html".to_owned())
        );
    }
}
