use indexmap::IndexMap;

use crate::app::lib::request::Environment;

use super::{parse_json, push_form_pair, request, response_body, Error, Translation};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepL {
    api_key: String,
    base_url: String,
}

impl DeepL {
    pub fn new(plan: &str, api_key: &str) -> Self {
        let base_url = if plan == "free" {
            "https://api-free.deepl.com"
        } else {
            "https://api.deepl.com"
        };
        Self {
            api_key: api_key.to_owned(),
            base_url: base_url.to_owned(),
        }
    }

    pub fn with_base_url(api_key: &str, base_url: &str) -> Self {
        Self {
            api_key: api_key.to_owned(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn translate(
        &self,
        environment: &Environment,
        texts: &[String],
        source_language: Option<&str>,
        target_language: &str,
    ) -> Result<Vec<Translation>, Error> {
        let mut pairs = Vec::new();
        for text in texts {
            push_form_pair(&mut pairs, "text", Some(text));
        }
        let source = source_language.map(str::to_uppercase);
        push_form_pair(&mut pairs, "source_lang", source.as_deref());
        push_form_pair(&mut pairs, "target_lang", Some(target_language));
        push_form_pair(&mut pairs, "tag_handling", Some("html"));
        let body = pairs.join("&").into_bytes();
        let authorization = format!("DeepL-Auth-Key {}", self.api_key);
        let response = request(
            environment,
            "post",
            &format!("{}/v2/translate", self.base_url),
            Some(body),
            &[
                ("Authorization", authorization.as_str()),
                ("Content-Type", "application/x-www-form-urlencoded"),
            ],
            false,
        )?;
        match response.code {
            429 => Err(Error::TooManyRequests),
            456 => Err(Error::QuotaExceeded),
            200..=299 => {
                let body = response_body(response)?;
                self.transform_response(&body)
            }
            _ => Err(Error::UnexpectedResponse),
        }
    }

    pub fn languages(
        &self,
        environment: &Environment,
    ) -> Result<IndexMap<Option<String>, Vec<String>>, Error> {
        let mut source_languages = vec![None];
        source_languages.extend(
            self.fetch_languages(environment, "source")?
                .into_iter()
                .map(Some),
        );
        let mut target_languages = vec!["en".to_owned(), "pt".to_owned()];
        target_languages.extend(self.fetch_languages(environment, "target")?);

        Ok(source_languages
            .into_iter()
            .map(|source| {
                let targets = target_languages
                    .iter()
                    .filter(|target| source.as_ref() != Some(*target))
                    .cloned()
                    .collect();
                (source, targets)
            })
            .collect())
    }

    pub fn transform_response(&self, body: &[u8]) -> Result<Vec<Translation>, Error> {
        let data = match parse_json(body) {
            Ok(value) => value,
            Err(Error::Json(_)) => return Err(Error::UnexpectedResponse),
            Err(error) => return Err(error),
        };
        let translations = data
            .as_object()
            .and_then(|object| object.get("translations"))
            .and_then(serde_json::Value::as_array)
            .ok_or(Error::UnexpectedResponse)?;

        translations
            .iter()
            .map(|translation| {
                let translation = translation.as_object().ok_or(Error::UnexpectedResponse)?;
                let detected_source_language = match translation.get("detected_source_language") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::String(value)) => {
                        Some(serde_json::Value::String(value.to_lowercase()))
                    }
                    Some(_) => return Err(Error::UnexpectedResponse),
                };
                Ok(Translation {
                    text: translation
                        .get("text")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null),
                    detected_source_language,
                    provider: serde_json::Value::String("DeepL.com".to_owned()),
                })
            })
            .collect()
    }

    fn fetch_languages(
        &self,
        environment: &Environment,
        language_type: &str,
    ) -> Result<Vec<String>, Error> {
        let authorization = format!("DeepL-Auth-Key {}", self.api_key);
        let response = request(
            environment,
            "get",
            &format!("{}/v2/languages?type={language_type}", self.base_url),
            None,
            &[("Authorization", authorization.as_str())],
            false,
        )?;
        let body = match response.code {
            429 => return Err(Error::TooManyRequests),
            456 => return Err(Error::QuotaExceeded),
            200..=299 => response_body(response)?,
            _ => return Err(Error::UnexpectedResponse),
        };
        let data = parse_json(&body)?;
        let languages = data.as_array().ok_or(Error::UnexpectedResponse)?;
        languages
            .iter()
            .map(|language| {
                let language = language
                    .as_object()
                    .and_then(|object| object.get("language"))
                    .and_then(serde_json::Value::as_str)
                    .ok_or(Error::UnexpectedResponse)?;
                normalize_language(language)
            })
            .collect()
    }
}

pub fn normalize_language(language: &str) -> Result<String, Error> {
    let mut subtags = language
        .split(['_', '-'])
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let Some(first) = subtags.first_mut().filter(|value| !value.is_empty()) else {
        return Err(Error::UnexpectedResponse);
    };
    *first = first.to_lowercase();
    if let Some(second) = subtags.get_mut(1).filter(|value| !value.is_empty()) {
        *second = second.to_uppercase();
    } else if subtags.len() > 1 {
        return Err(Error::UnexpectedResponse);
    }
    Ok(subtags.join("-"))
}
