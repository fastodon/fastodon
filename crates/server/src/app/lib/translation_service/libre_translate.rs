use crate::vendor::ruby_string::is_blank;
use indexmap::IndexMap;

use crate::app::lib::request::Environment;

use super::{parse_json, request, response_body, Error, Translation};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibreTranslate {
    base_url: String,
    api_key: Option<String>,
}

impl LibreTranslate {
    pub fn new(base_url: &str, api_key: Option<&str>) -> Self {
        Self {
            base_url: base_url.to_owned(),
            api_key: api_key.map(str::to_owned),
        }
    }

    pub fn translate(
        &self,
        environment: &Environment,
        texts: &[String],
        source_language: Option<&str>,
        target_language: &str,
    ) -> Result<Vec<Translation>, Error> {
        let mut body = serde_json::Map::new();
        body.insert(
            "q".to_owned(),
            serde_json::Value::Array(
                texts
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            ),
        );
        body.insert(
            "source".to_owned(),
            serde_json::Value::String(
                source_language
                    .filter(|value| !is_blank(value))
                    .unwrap_or("auto")
                    .to_owned(),
            ),
        );
        body.insert(
            "target".to_owned(),
            serde_json::Value::String(target_language.to_owned()),
        );
        body.insert(
            "format".to_owned(),
            serde_json::Value::String("html".to_owned()),
        );
        body.insert(
            "api_key".to_owned(),
            self.api_key
                .clone()
                .map_or(serde_json::Value::Null, serde_json::Value::String),
        );
        let body = serde_json::to_vec(&body).map_err(|error| Error::Json(error.to_string()))?;
        let response = request(
            environment,
            "post",
            &format!("{}/translate", self.base_url),
            Some(body),
            &[("Content-Type", "application/json")],
            true,
        )?;
        match response.code {
            429 => Err(Error::TooManyRequests),
            403 => Err(Error::QuotaExceeded),
            200..=299 => {
                let body = response_body(response)?;
                self.transform_response(&body, source_language)
            }
            _ => Err(Error::UnexpectedResponse),
        }
    }

    pub fn languages(
        &self,
        environment: &Environment,
    ) -> Result<IndexMap<Option<String>, Vec<String>>, Error> {
        let response = request(
            environment,
            "get",
            &format!("{}/languages", self.base_url),
            None,
            &[("Content-Type", "application/json")],
            true,
        )?;
        let body = match response.code {
            429 => return Err(Error::TooManyRequests),
            403 => return Err(Error::QuotaExceeded),
            200..=299 => response_body(response)?,
            _ => return Err(Error::UnexpectedResponse),
        };
        let data = parse_json(&body)?;
        let languages = data.as_array().ok_or(Error::UnexpectedResponse)?;
        let mut output = IndexMap::new();
        for language in languages {
            let language = language.as_object().ok_or(Error::UnexpectedResponse)?;
            let code = language
                .get("code")
                .and_then(serde_json::Value::as_str)
                .ok_or(Error::UnexpectedResponse)?
                .to_owned();
            let targets = language
                .get("targets")
                .and_then(serde_json::Value::as_array)
                .ok_or(Error::UnexpectedResponse)?
                .iter()
                .map(|target| {
                    target
                        .as_str()
                        .map(str::to_owned)
                        .ok_or(Error::UnexpectedResponse)
                })
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|target| target != &code)
                .collect();
            output.insert(Some(code), targets);
        }
        let mut automatic = output.values().flatten().cloned().collect::<Vec<String>>();
        automatic.sort();
        automatic.dedup();
        output.insert(None, automatic);
        Ok(output)
    }

    pub fn transform_response(
        &self,
        body: &[u8],
        source_language: Option<&str>,
    ) -> Result<Vec<Translation>, Error> {
        let data = match parse_json(body) {
            Ok(value) => value,
            Err(Error::Json(_)) => return Err(Error::UnexpectedResponse),
            Err(error) => return Err(error),
        };
        let data = data.as_object().ok_or(Error::UnexpectedResponse)?;
        let texts = data
            .get("translatedText")
            .and_then(serde_json::Value::as_array)
            .ok_or(Error::UnexpectedResponse)?;
        let detected = data
            .get("detectedLanguage")
            .and_then(serde_json::Value::as_array);

        texts
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let detected_source_language = detected
                    .and_then(|values| values.get(index))
                    .and_then(serde_json::Value::as_object)
                    .and_then(|value| value.get("language"))
                    .filter(|value| {
                        !matches!(
                            value,
                            serde_json::Value::Null | serde_json::Value::Bool(false)
                        )
                    })
                    .cloned()
                    .or_else(|| {
                        source_language.map(|value| serde_json::Value::String(value.to_owned()))
                    });
                Ok(Translation {
                    text: text.clone(),
                    detected_source_language,
                    provider: serde_json::Value::String("LibreTranslate".to_owned()),
                })
            })
            .collect()
    }
}
