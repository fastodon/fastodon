use serde_json::Value;

use crate::app::helpers::json_ld_helper::{
    body_to_json, non_matching_uri_hosts, response_error_unsalvageable, response_successful,
    FetchError,
};
use crate::app::lib::request::{Environment, PreparedRequest, Signer, DEFAULT_BODY_LIMIT};

pub const ACCEPT: &str = "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\", application/activity+json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Refuse,

    Fetch {
        url: String,
        authorization: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct Dereferencer {
    uri: String,
    permitted_origin: Option<String>,
}

impl Dereferencer {
    pub fn new(uri: &str, permitted_origin: Option<&str>) -> Self {
        Self {
            uri: uri.to_owned(),
            permitted_origin: permitted_origin.map(str::to_owned),
        }
    }

    pub fn is_bear_cap(&self) -> bool {
        self.uri.starts_with("bear:")
    }

    fn bear_cap(&self) -> Option<Vec<(String, Option<String>)>> {
        let without_fragment = self.uri.split('#').next().unwrap_or_default();
        let (_, query) = without_fragment.split_once('?')?;

        let mut pairs = Vec::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (key, raw) = match pair.split_once('=') {
                Some((key, raw)) => (key, Some(raw)),
                None => (pair, None),
            };
            pairs.push((query_decode(key), raw.map(query_decode)));
        }
        Some(pairs)
    }

    fn bear_cap_value(&self, key: &str) -> Option<Option<String>> {
        let pairs = self.bear_cap()?;
        Some(
            pairs
                .iter()
                .rev()
                .find(|(name, _)| name == key)
                .and_then(|(_, value)| value.clone()),
        )
    }

    pub fn plan(&self) -> Plan {
        let (url, authorization) = if self.is_bear_cap() {
            let Some(url) = self.bear_cap_value("u") else {
                return Plan::Refuse;
            };
            let token = self
                .bear_cap_value("t")
                .and_then(|value| value)
                .unwrap_or_default();
            (url, Some(format!("Bearer {token}")))
        } else {
            (Some(self.uri.clone()), None)
        };

        let permitted_origin = self.permitted_origin.as_deref().unwrap_or_default();
        if non_matching_uri_hosts(permitted_origin, url.as_deref()).unwrap_or(true) {
            return Plan::Refuse;
        }

        Plan::Fetch {
            url: url.unwrap_or_default(),
            authorization,
        }
    }

    pub async fn object(
        &self,
        date: &str,
        environment: &Environment,
        signer: Option<Signer<'_>>,
    ) -> Result<Option<Value>, FetchError> {
        let Plan::Fetch { url, authorization } = self.plan() else {
            return Ok(None);
        };

        let mut request = PreparedRequest::new("get", &url, date, None, environment)
            .map_err(FetchError::Request)?;
        request.add_headers("Accept", ACCEPT);
        if let Some(authorization) = &authorization {
            request.add_headers("Authorization", authorization);
        }

        let signer = signer.cloned();

        crate::app::lib::request::detached(move || {
            let mut response = request
                .perform(signer.as_ref())
                .map_err(FetchError::Request)?;

            let code = response.code;
            if code != 200 {
                if !response_successful(code) && !response_error_unsalvageable(code) {
                    return Err(FetchError::UnexpectedResponse(code));
                }
                return Ok(None);
            }

            let body = response
                .body_with_limit(DEFAULT_BODY_LIMIT)
                .map_err(FetchError::Request)?;

            let json = body_to_json(&String::from_utf8_lossy(&body), None);
            Ok(json.filter(|json| {
                !crate::app::helpers::json_ld_helper::blank(json)
                    && json.get("id").and_then(Value::as_str) == Some(url.as_str())
            }))
        })
        .await
    }
}

fn query_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        let hex = |offset: usize| -> Option<u8> {
            let byte = *bytes.get(index + offset)?;
            (byte as char).to_digit(16).map(|digit| digit as u8)
        };

        match (bytes[index], hex(1), hex(2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high << 4 | low);
                index += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://remote.example/users/alice";

    #[test]
    fn a_plain_uri_on_the_permitted_host_is_fetched_unsigned_by_token() {
        let plan = Dereferencer::new("https://remote.example/s/1", Some(ORIGIN)).plan();
        assert_eq!(
            plan,
            Plan::Fetch {
                url: "https://remote.example/s/1".into(),
                authorization: None,
            }
        );
    }

    #[test]
    fn a_uri_on_another_host_is_refused() {
        assert_eq!(
            Dereferencer::new("https://other.example/s/1", Some(ORIGIN)).plan(),
            Plan::Refuse
        );

        assert_eq!(
            Dereferencer::new("https://REMOTE.example/s/1", Some(ORIGIN)).plan(),
            Plan::Fetch {
                url: "https://REMOTE.example/s/1".into(),
                authorization: None,
            }
        );
    }

    #[test]
    fn non_http_schemes_are_refused() {
        for uri in [
            "file:///etc/passwd",
            "ftp://remote.example/s/1",
            "HTTPS://remote.example/s/1",
            "",
        ] {
            assert_eq!(
                Dereferencer::new(uri, Some(ORIGIN)).plan(),
                Plan::Refuse,
                "{uri}"
            );
        }
    }

    #[test]
    fn a_bearcap_fetches_its_u_with_its_t_as_a_bearer_token() {
        assert_eq!(
            Dereferencer::new("bear:?t=secret&u=https://remote.example/s/1", Some(ORIGIN)).plan(),
            Plan::Fetch {
                url: "https://remote.example/s/1".into(),
                authorization: Some("Bearer secret".into()),
            }
        );

        assert_eq!(
            Dereferencer::new(
                "bear:?t=s%20t&u=https%3A%2F%2Fremote.example%2Fs%2F1",
                Some(ORIGIN)
            )
            .plan(),
            Plan::Fetch {
                url: "https://remote.example/s/1".into(),
                authorization: Some("Bearer s t".into()),
            }
        );
    }

    #[test]
    fn a_bearcap_pointing_off_host_is_refused() {
        assert_eq!(
            Dereferencer::new("bear:?t=x&u=https://other.example/s/1", Some(ORIGIN)).plan(),
            Plan::Refuse
        );
    }

    #[test]
    fn a_bearcap_without_u_is_refused() {
        assert_eq!(
            Dereferencer::new("bear:?t=x", Some(ORIGIN)).plan(),
            Plan::Refuse
        );
        assert_eq!(
            Dereferencer::new("bear:?", Some(ORIGIN)).plan(),
            Plan::Refuse
        );
    }

    #[test]
    fn a_bearcap_without_a_query_is_refused_rather_than_a_crash() {
        for uri in [
            "bear:",
            "bear:#frag",
            "bear:x",
            "bear:#f?u=https://remote.example/s/1",
        ] {
            assert_eq!(
                Dereferencer::new(uri, Some(ORIGIN)).plan(),
                Plan::Refuse,
                "{uri}"
            );
        }
    }

    #[test]
    fn a_bearcap_without_t_still_sends_an_authorization_header() {
        assert_eq!(
            Dereferencer::new("bear:?u=https://remote.example/s/1", Some(ORIGIN)).plan(),
            Plan::Fetch {
                url: "https://remote.example/s/1".into(),
                authorization: Some("Bearer ".into()),
            }
        );
    }

    #[test]
    fn a_bearcap_never_decodes_plus_as_a_space() {
        assert_eq!(
            Dereferencer::new("bear:?t=a+b&u=https://remote.example/s/1", Some(ORIGIN)).plan(),
            Plan::Fetch {
                url: "https://remote.example/s/1".into(),
                authorization: Some("Bearer a+b".into()),
            }
        );
    }

    #[test]
    fn a_u_without_an_equals_is_a_nil_value_and_refuses() {
        assert_eq!(
            Dereferencer::new("bear:?t=x&u", Some(ORIGIN)).plan(),
            Plan::Refuse
        );
    }

    #[test]
    fn a_truncated_escape_before_a_multibyte_char_does_not_panic() {
        assert_eq!(
            Dereferencer::new("bear:?t=%aé&u=https://remote.example/s/1", Some(ORIGIN)).plan(),
            Plan::Fetch {
                url: "https://remote.example/s/1".into(),
                authorization: Some("Bearer %aé".into()),
            }
        );
    }

    #[test]
    fn a_hostless_permitted_origin_refuses_rather_than_raising() {
        for origin in [Some(""), None, Some("mailto:a@b")] {
            assert_eq!(
                Dereferencer::new("https://remote.example/s/1", origin).plan(),
                Plan::Refuse,
                "{origin:?}"
            );
        }
    }
}
