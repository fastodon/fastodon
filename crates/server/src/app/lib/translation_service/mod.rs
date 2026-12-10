pub mod deepl;
pub mod libre_translate;
pub mod translation;

use std::time::SystemTime;

use crate::app::lib::request::{Environment, PreparedRequest, Response};

pub use deepl::DeepL;
pub use libre_translate::LibreTranslate;
pub use translation::Translation;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("translation service is not configured")]
    NotConfigured,
    #[error("translation service rate limit exceeded")]
    TooManyRequests,
    #[error("translation service quota exceeded")]
    QuotaExceeded,
    #[error("unexpected translation service response")]
    UnexpectedResponse,
    #[error("translation service JSON error: {0}")]
    Json(String),
    #[error("translation service request error: {0:?}")]
    Request(crate::app::lib::request::Error),
}

impl From<crate::app::lib::request::Error> for Error {
    fn from(value: crate::app::lib::request::Error) -> Self {
        Self::Request(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configuration {
    pub deepl_plan: String,
    pub deepl_api_key: Option<String>,
    pub libre_translate_endpoint: Option<String>,
    pub libre_translate_api_key: Option<String>,
}

impl Configuration {
    pub fn from_env() -> Self {
        let environment = crate::config::env::process();
        let get = |key| crate::config::env::get(environment, key).map(str::to_owned);
        Self {
            deepl_plan: get("DEEPL_PLAN").unwrap_or_else(|| "free".to_owned()),
            deepl_api_key: get("DEEPL_API_KEY"),
            libre_translate_endpoint: get("LIBRE_TRANSLATE_ENDPOINT"),
            libre_translate_api_key: get("LIBRE_TRANSLATE_API_KEY"),
        }
    }

    pub fn configured(&self) -> bool {
        !crate::vendor::ruby_string::is_nil_or_blank(self.deepl_api_key.as_deref())
            || !crate::vendor::ruby_string::is_nil_or_blank(
                self.libre_translate_endpoint.as_deref(),
            )
    }

    pub fn service(&self) -> Result<Service, Error> {
        if let Some(api_key) = self
            .deepl_api_key
            .as_deref()
            .filter(|value| !crate::vendor::ruby_string::is_blank(value))
        {
            return Ok(Service::DeepL(DeepL::new(&self.deepl_plan, api_key)));
        }
        if let Some(endpoint) = self
            .libre_translate_endpoint
            .as_deref()
            .filter(|value| !crate::vendor::ruby_string::is_blank(value))
        {
            return Ok(Service::LibreTranslate(LibreTranslate::new(
                endpoint,
                self.libre_translate_api_key.as_deref(),
            )));
        }
        Err(Error::NotConfigured)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    DeepL(DeepL),
    LibreTranslate(LibreTranslate),
}

impl Service {
    pub fn translate(
        &self,
        environment: &Environment,
        texts: &[String],
        source_language: Option<&str>,
        target_language: &str,
    ) -> Result<Vec<Translation>, Error> {
        match self {
            Self::DeepL(service) => {
                service.translate(environment, texts, source_language, target_language)
            }
            Self::LibreTranslate(service) => {
                service.translate(environment, texts, source_language, target_language)
            }
        }
    }

    pub fn languages(
        &self,
        environment: &Environment,
    ) -> Result<indexmap::IndexMap<Option<String>, Vec<String>>, Error> {
        match self {
            Self::DeepL(service) => service.languages(environment),
            Self::LibreTranslate(service) => service.languages(environment),
        }
    }
}

pub fn configured() -> Result<Service, Error> {
    Configuration::from_env().service()
}

pub fn configured_p() -> bool {
    Configuration::from_env().configured()
}

fn request(
    environment: &Environment,
    verb: &str,
    url: &str,
    body: Option<Vec<u8>>,
    headers: &[(&str, &str)],
    allow_local: bool,
) -> Result<Response, Error> {
    let date = httpdate::fmt_http_date(SystemTime::now());
    let mut request = PreparedRequest::new(verb, url, &date, body, environment)?;
    for (name, value) in headers {
        request.add_headers(name, value);
    }
    if allow_local {
        request.allow_local();
    }
    Ok(request.perform(None)?)
}

fn response_body(mut response: Response) -> Result<Vec<u8>, Error> {
    Ok(response.body_with_limit(crate::app::lib::request::DEFAULT_BODY_LIMIT)?)
}

pub fn form_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                encoded.push(*byte as char);
            }
            b' ' => encoded.push('+'),
            byte => crate::vendor::hex::push_percent_upper(&mut encoded, *byte),
        }
    }
    encoded
}

fn push_form_pair(output: &mut Vec<String>, key: &str, value: Option<&str>) {
    let key = form_component(key);
    match value {
        Some(value) => output.push(format!("{key}={}", form_component(value))),
        None => output.push(key),
    }
}

fn parse_json(body: &[u8]) -> Result<serde_json::Value, Error> {
    serde_json::from_slice(body).map_err(|error| Error::Json(error.to_string()))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    use super::deepl::normalize_language;
    use super::*;

    #[derive(serde::Deserialize)]
    struct UpstreamFailure {
        kind: String,
        provider: String,
        input: String,
        error: String,
    }

    fn environment() -> Environment {
        Environment {
            user_agent: "translation-test".to_owned(),
            transport: Default::default(),
            exceptions: vec![crate::vendor::cidr::Cidr::parse("127.0.0.0/8").unwrap()],
        }
    }

    fn restricted_environment() -> Environment {
        Environment {
            exceptions: Vec::new(),
            ..environment()
        }
    }

    fn server(
        responses: Vec<(u16, &'static str)>,
    ) -> (String, mpsc::Receiver<String>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = mpsc::channel();
        let handle = thread::spawn(move || {
            for (code, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0_u8; 4096];
                let header_end = loop {
                    let read = stream.read(&mut buffer).unwrap();
                    request.extend_from_slice(&buffer[..read]);
                    if let Some(position) =
                        request.windows(4).position(|window| window == b"\r\n\r\n")
                    {
                        break position + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        line.split_once(':').and_then(|(name, value)| {
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().unwrap())
                        })
                    })
                    .unwrap_or(0);
                while request.len() < header_end + content_length {
                    let read = stream.read(&mut buffer).unwrap();
                    request.extend_from_slice(&buffer[..read]);
                }
                sender.send(String::from_utf8(request).unwrap()).unwrap();
                let reason = match code {
                    200 => "OK",
                    403 => "Forbidden",
                    429 => "Too Many Requests",
                    456 => "Quota Exceeded",
                    _ => "Error",
                };
                write!(
                    stream,
                    "HTTP/1.1 {code} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (format!("http://{address}"), receiver, handle)
    }

    fn request_body(request: &str) -> &str {
        request.split_once("\r\n\r\n").unwrap().1
    }

    #[test]
    fn configuration_uses_deepl_precedence_and_blank_semantics() {
        let mut configuration = Configuration {
            deepl_plan: "advanced".to_owned(),
            deepl_api_key: Some("key".to_owned()),
            libre_translate_endpoint: Some("https://libre.example".to_owned()),
            libre_translate_api_key: Some("libre-key".to_owned()),
        };
        assert!(configuration.configured());
        assert!(matches!(
            configuration.service().unwrap(),
            Service::DeepL(_)
        ));
        configuration.deepl_api_key = Some(" \t".to_owned());
        assert!(matches!(
            configuration.service().unwrap(),
            Service::LibreTranslate(_)
        ));
        configuration.libre_translate_endpoint = Some(String::new());
        assert!(!configuration.configured());
        assert!(matches!(configuration.service(), Err(Error::NotConfigured)));
        assert_eq!(
            serde_json::to_value(Translation::default()).unwrap(),
            serde_json::json!({
                "text": null,
                "detected_source_language": null,
                "provider": null
            })
        );
    }

    #[test]
    fn form_encoding_and_language_normalization_match_http_rb() {
        let mut pairs = Vec::new();
        for text in ["a b", "x+y&z", "é"] {
            push_form_pair(&mut pairs, "text", Some(text));
        }
        push_form_pair(&mut pairs, "source_lang", None);
        assert_eq!(
            pairs.join("&"),
            "text=a+b&text=x%2By%26z&text=%C3%A9&source_lang"
        );
        assert_eq!(normalize_language("EN").unwrap(), "en");
        assert_eq!(normalize_language("en-us").unwrap(), "en-US");
        assert_eq!(normalize_language("pt_BR").unwrap(), "pt-BR");
        assert_eq!(normalize_language("ZH-hant-TW").unwrap(), "zh-HANT-TW");
        assert!(matches!(
            normalize_language(""),
            Err(Error::UnexpectedResponse)
        ));
        assert!(matches!(
            normalize_language("-"),
            Err(Error::UnexpectedResponse)
        ));
    }

    #[test]
    fn malformed_success_documents_fail_as_unexpected_responses() {
        let deepl = DeepL::new("advanced", "key");
        let libre = LibreTranslate::new("https://example.test", Some("key"));
        for body in [b"XXX".as_slice(), b"null", b"[]"] {
            assert!(matches!(
                deepl.transform_response(body),
                Err(Error::UnexpectedResponse)
            ));
        }
        for body in [b"XXX".as_slice(), b"null", b"[]"] {
            assert!(matches!(
                libre.transform_response(body, Some("es")),
                Err(Error::UnexpectedResponse)
            ));
        }
        let failures: Vec<UpstreamFailure> =
            serde_json::from_str(include_str!("upstream_failures.json")).unwrap();
        assert_eq!(failures.len(), 6);
        for failure in failures {
            assert_eq!(failure.error, "NoMethodError");
            let result = match (failure.kind.as_str(), failure.provider.as_str()) {
                ("response", "deepl") => deepl
                    .transform_response(failure.input.as_bytes())
                    .map(|_| ()),
                ("response", "libre") => libre
                    .transform_response(failure.input.as_bytes(), Some("es"))
                    .map(|_| ()),
                ("language", "deepl") => normalize_language(&failure.input).map(|_| ()),
                _ => panic!("unknown fixture row"),
            };
            assert!(matches!(result, Err(Error::UnexpectedResponse)));
        }
    }

    #[test]
    fn deepl_uses_the_wire_format_and_builds_language_matrix() {
        let (base_url, requests, handle) = server(vec![
            (
                200,
                r#"{"translations":[{"detected_source_language":"DE","text":"Good morning"},{"detected_source_language":"DE","text":"Good night"}]}"#,
            ),
            (
                200,
                r#"[{"language":"EN","name":"English"},{"language":"UK","name":"Ukrainian"}]"#,
            ),
            (
                200,
                r#"[{"language":"EN-GB","name":"English"},{"language":"ZH","name":"Chinese"}]"#,
            ),
            (429, ""),
        ]);
        let service = DeepL::with_base_url("my-api-key", &base_url);
        let translated = service
            .translate(
                &environment(),
                &["Guten Morgen".to_owned(), "Gute Nacht".to_owned()],
                Some("de"),
                "en",
            )
            .unwrap();
        assert_eq!(translated.len(), 2);
        assert_eq!(translated[0].text(), Some("Good morning"));
        assert_eq!(translated[0].detected_source_language(), Some("de"));
        assert_eq!(translated[0].provider(), Some("DeepL.com"));
        let request = requests.recv().unwrap();
        assert!(request.starts_with("POST /v2/translate HTTP/1.1\r\n"));
        assert!(request.contains("Authorization: DeepL-Auth-Key my-api-key\r\n"));
        assert_eq!(
            request_body(&request),
            "text=Guten+Morgen&text=Gute+Nacht&source_lang=DE&target_lang=en&tag_handling=html"
        );

        let languages = service.languages(&environment()).unwrap();
        assert_eq!(
            languages.keys().cloned().collect::<Vec<_>>(),
            [None, Some("en".to_owned()), Some("uk".to_owned())]
        );
        assert_eq!(
            languages.get(&Some("en".to_owned())).unwrap(),
            &["pt", "en-GB", "zh"]
        );
        assert_eq!(
            languages.get(&Some("uk".to_owned())).unwrap(),
            &["en", "pt", "en-GB", "zh"]
        );
        assert_eq!(languages.get(&None).unwrap(), &["en", "pt", "en-GB", "zh"]);
        assert!(requests
            .recv()
            .unwrap()
            .starts_with("GET /v2/languages?type=source HTTP/1.1\r\n"));
        assert!(requests
            .recv()
            .unwrap()
            .starts_with("GET /v2/languages?type=target HTTP/1.1\r\n"));
        assert!(matches!(
            service.translate(&environment(), &["x".to_owned()], None, "en"),
            Err(Error::TooManyRequests)
        ));
        handle.join().unwrap();
    }

    #[test]
    fn libre_translate_uses_json_wire_format_and_builds_language_matrix() {
        let (base_url, requests, handle) = server(vec![
            (
                200,
                r#"{"detectedLanguage":[{"confidence":92,"language":"de"}],"translatedText":["Good morning"]}"#,
            ),
            (
                200,
                r#"[{"code":"en","targets":["de","en","es"]},{"code":"da","targets":["en","pt"]}]"#,
            ),
            (403, ""),
        ]);
        let service = LibreTranslate::new(&base_url, Some("my-api-key"));
        let translated = service
            .translate(
                &restricted_environment(),
                &["Guten Morgen".to_owned()],
                None,
                "en",
            )
            .unwrap();
        assert_eq!(translated[0].text(), Some("Good morning"));
        assert_eq!(translated[0].detected_source_language(), Some("de"));
        assert_eq!(translated[0].provider(), Some("LibreTranslate"));
        let request = requests.recv().unwrap();
        assert!(request.starts_with("POST /translate HTTP/1.1\r\n"));
        assert_eq!(
            request_body(&request),
            r#"{"q":["Guten Morgen"],"source":"auto","target":"en","format":"html","api_key":"my-api-key"}"#
        );

        let languages = service.languages(&restricted_environment()).unwrap();
        assert_eq!(
            languages.keys().cloned().collect::<Vec<_>>(),
            [Some("en".to_owned()), Some("da".to_owned()), None]
        );
        assert_eq!(
            languages.get(&Some("en".to_owned())).unwrap(),
            &["de", "es"]
        );
        assert_eq!(
            languages.get(&Some("da".to_owned())).unwrap(),
            &["en", "pt"]
        );
        assert_eq!(languages.get(&None).unwrap(), &["de", "en", "es", "pt"]);
        assert!(requests
            .recv()
            .unwrap()
            .starts_with("GET /languages HTTP/1.1\r\n"));
        assert!(matches!(
            service.translate(
                &restricted_environment(),
                &["x".to_owned()],
                Some("en"),
                "de"
            ),
            Err(Error::QuotaExceeded)
        ));
        handle.join().unwrap();
    }
}
