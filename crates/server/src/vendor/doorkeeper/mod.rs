use crate::vendor::ruby_string::is_blank;

pub mod application;

pub const DEFAULT_SCOPES: [&str; 1] = ["read"];

pub const OPTIONAL_SCOPES: [&str; 47] = [
    "profile",
    "write",
    "write:accounts",
    "write:blocks",
    "write:bookmarks",
    "write:collections",
    "write:conversations",
    "write:favourites",
    "write:filters",
    "write:follows",
    "write:lists",
    "write:media",
    "write:mutes",
    "write:notifications",
    "write:reports",
    "write:statuses",
    "read",
    "read:accounts",
    "read:blocks",
    "read:bookmarks",
    "read:collections",
    "read:favourites",
    "read:filters",
    "read:follows",
    "read:lists",
    "read:mutes",
    "read:notifications",
    "read:search",
    "read:statuses",
    "follow",
    "push",
    "admin:read",
    "admin:read:accounts",
    "admin:read:reports",
    "admin:read:domain_allows",
    "admin:read:domain_blocks",
    "admin:read:ip_blocks",
    "admin:read:email_domain_blocks",
    "admin:read:canonical_email_blocks",
    "admin:write",
    "admin:write:accounts",
    "admin:write:reports",
    "admin:write:domain_allows",
    "admin:write:domain_blocks",
    "admin:write:ip_blocks",
    "admin:write:email_domain_blocks",
    "admin:write:canonical_email_blocks",
];

pub const GRANT_FLOWS: [&str; 2] = ["authorization_code", "client_credentials"];

pub const FORBIDDEN_REDIRECT_SCHEMES: [&str; 3] = ["data", "vbscript", "javascript"];

pub const OOB_REDIRECT_URIS: [&str; 2] = [
    "urn:ietf:wg:oauth:2.0:oob",
    "urn:ietf:wg:oauth:2.0:oob:auto",
];

/// `I18n.t(error, scope: %i[doorkeeper errors messages])` for the errors whose message takes no
/// value: Mastodon's `config/locales/doorkeeper.en.yml` over the gem's own `en.yml`.
pub fn error_description(error: &str) -> &'static str {
    match error {
        "invalid_client" => "Client authentication failed due to unknown client, no client authentication included, or unsupported authentication method.",
        "invalid_grant" => "The provided authorization grant is invalid, expired, revoked, does not match the redirection URI used in the authorization request, or was issued to another client.",
        "invalid_redirect_uri" => "The redirect uri included is not valid.",
        "invalid_request" => "The request is missing a required parameter, includes an unsupported parameter value, or is otherwise malformed.",
        "invalid_scope" => "The requested scope is invalid, unknown, or malformed.",
        "invalid_token.expired" => "The access token expired",
        "invalid_token.revoked" => "The access token was revoked",
        "server_error" => "The authorization server encountered an unexpected condition which prevented it from fulfilling the request.",
        "unsupported_grant_type" => "The authorization grant type is not supported by the authorization server.",
        "unsupported_response_mode" => "The authorization server does not support this response mode.",
        "unsupported_response_type" => "The authorization server does not support this response type.",
        _ => "The access token is invalid",
    }
}

pub fn server_scopes() -> Vec<String> {
    scopes_from_array(
        &DEFAULT_SCOPES
            .iter()
            .chain(OPTIONAL_SCOPES.iter())
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
    )
}

pub fn default_scopes_string() -> String {
    scopes_from_array(
        &DEFAULT_SCOPES
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
    )
    .join(" ")
}

pub fn scopes_from_string(value: &str) -> Vec<String> {
    scopes_from_array(
        &value
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>(),
    )
}

pub fn scopes_from_array(values: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(values.len());
    for value in values {
        if !out.contains(value) {
            out.push(value.clone());
        }
    }
    out
}

pub fn scopes_match_configured(scope_str: &str) -> bool {
    if is_blank(scope_str) {
        return false;
    }
    if scope_str.contains(['\n', '\r', '\t']) {
        return false;
    }
    let allowed = server_scopes();
    scopes_from_string(scope_str)
        .iter()
        .all(|scope| allowed.contains(scope))
}

pub fn unique_token() -> String {
    crate::vendor::secure_random::urlsafe_base64(32)
}

pub fn allow_blank_redirect_uri() -> bool {
    !GRANT_FLOWS.contains(&"authorization_code") && !GRANT_FLOWS.contains(&"implicit")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectUriError {
    Blank,
    ForbiddenUri,
    FragmentPresent,
    UnspecifiedScheme,
    RelativeUri,
    InvalidUri,
}

impl RedirectUriError {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Blank => "blank",
            Self::ForbiddenUri => "forbidden_uri",
            Self::FragmentPresent => "fragment_present",
            Self::UnspecifiedScheme => "unspecified_scheme",
            Self::RelativeUri => "relative_uri",
            Self::InvalidUri => "invalid_uri",
        }
    }

    pub fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        crate::app::lib::validation_error_formatter::Entry::new(
            crate::vendor::doorkeeper::application::MODEL_NAME,
            "redirect_uri",
            self.kind(),
        )
    }

    pub fn message(self) -> String {
        self.entry()
            .message(&crate::app::lib::validation_error_formatter::current_locale())
    }
}

pub fn validate_redirect_uri(value: &str) -> Vec<RedirectUriError> {
    if is_blank(value) {
        if allow_blank_redirect_uri() {
            return Vec::new();
        }
        return vec![RedirectUriError::Blank];
    }

    let mut errors = Vec::new();
    for candidate in value.split_whitespace() {
        if OOB_REDIRECT_URIS.contains(&candidate) {
            continue;
        }
        let Ok(uri) = crate::vendor::ruby_uri::parse(candidate) else {
            return vec![RedirectUriError::InvalidUri];
        };

        let scheme = uri
            .scheme
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if FORBIDDEN_REDIRECT_SCHEMES.contains(&scheme.as_str()) {
            errors.push(RedirectUriError::ForbiddenUri);
        }
        if uri.fragment.is_some() {
            errors.push(RedirectUriError::FragmentPresent);
        }
        if uri.opaque.is_some() || scheme == "localhost" {
            errors.push(RedirectUriError::UnspecifiedScheme);
        }
        if uri.scheme.is_none() && uri.host.as_deref().unwrap_or_default().is_empty() {
            errors.push(RedirectUriError::RelativeUri);
        }
        if matches!(scheme.as_str(), "http" | "https")
            && uri.host.as_deref().unwrap_or_default().is_empty()
        {
            errors.push(RedirectUriError::InvalidUri);
        }
    }
    errors
}

pub fn redirect_uri_value(single: Option<&str>, list: &[String]) -> String {
    if !list.is_empty() {
        return list.join("\n");
    }
    single.unwrap_or_default().to_owned()
}

pub fn redirect_uri_matches(requested: &str, registered: &str) -> bool {
    if !validate_redirect_uri(requested).is_empty() {
        return false;
    }
    registered
        .split_whitespace()
        .any(|candidate| redirect_uri_candidate_matches(requested, candidate))
}

fn redirect_uri_candidate_matches(requested: &str, registered: &str) -> bool {
    let (Ok(mut requested), Ok(mut registered)) = (
        crate::vendor::ruby_uri::parse(requested),
        crate::vendor::ruby_uri::parse(registered),
    ) else {
        return false;
    };
    if let Some(query) = registered.query.as_deref() {
        let Some(requested_query) = requested.query.as_deref() else {
            return false;
        };
        let mut expected = query.split('&').collect::<Vec<_>>();
        let mut actual = requested_query.split('&').collect::<Vec<_>>();
        expected.sort_unstable();
        actual.sort_unstable();
        if expected != actual {
            return false;
        }
        registered.query = None;
    }
    requested.query = None;
    let loopback = |uri: &crate::vendor::ruby_uri::Uri| {
        uri.host
            .as_deref()
            .and_then(|host| host.parse::<std::net::IpAddr>().ok())
            .is_some_and(|ip| ip.is_loopback())
    };
    if loopback(&requested) && loopback(&registered) {
        requested.port = None;
        registered.port = None;
    }
    requested == registered
}

/// A `Rack::Utils.parse_query` value: one string, a bare key, or the values of a repeated key.
enum QueryValue {
    One(Option<String>),
    Many(Vec<Option<String>>),
}

/// `Doorkeeper::OAuth::Authorization::URIBuilder.uri_with_query`: the URL's own query,
/// parsed with `Rack::Utils.parse_query`, merged with `parameters`, with blank values
/// dropped and rebuilt with `Rack::Utils.build_query`.
///
/// Errs where `URI.parse` or `URI#query=` raise: an unparsable URL, or an opaque one such
/// as the out-of-band `urn:ietf:wg:oauth:2.0:oob` ("query conflicts with opaque").
pub fn uri_with_query(url: &str, parameters: &[(&str, Option<String>)]) -> Result<String, String> {
    let mut uri = crate::vendor::ruby_uri::parse(url).map_err(|error| format!("{error:?}"))?;

    let mut query: Vec<(String, QueryValue)> = Vec::new();
    for (key, value) in crate::vendor::rack::query_pairs(uri.query.as_deref().unwrap_or_default()) {
        match query.iter_mut().find(|(name, _)| *name == key) {
            Some((_, QueryValue::Many(values))) => values.push(value),
            Some((_, slot)) => {
                let QueryValue::One(first) = std::mem::replace(slot, QueryValue::Many(Vec::new()))
                else {
                    unreachable!()
                };
                *slot = QueryValue::Many(vec![first, value]);
            }
            None => query.push((key, QueryValue::One(value))),
        }
    }
    for (key, value) in parameters {
        let value = QueryValue::One(value.clone());
        match query.iter_mut().find(|(name, _)| name == key) {
            Some((_, slot)) => *slot = value,
            None => query.push(((*key).to_owned(), value)),
        }
    }

    // `parameters.reject! { |_, value| value.blank? }`: nil and blank strings go; an array
    // of a repeated key is never empty.
    let built: Vec<String> = query
        .iter()
        .filter(|(_, value)| match value {
            QueryValue::One(value) => !value
                .as_deref()
                .is_none_or(crate::vendor::ruby_string::is_blank),
            QueryValue::Many(_) => true,
        })
        .flat_map(|(key, value)| {
            let values = match value {
                QueryValue::One(value) => vec![value.clone()],
                QueryValue::Many(values) => values.clone(),
            };
            values.into_iter().map(move |value| match value {
                Some(value) => format!(
                    "{}={}",
                    crate::vendor::hex::www_form_component(key),
                    crate::vendor::hex::www_form_component(&value)
                ),
                None => crate::vendor::hex::www_form_component(key),
            })
        })
        .collect();

    if uri.opaque.is_some() {
        return Err("query conflicts with opaque".to_owned());
    }
    uri.query = Some(built.join("&"));
    Ok(uri.to_s())
}

#[cfg(test)]
mod tests {

    #[test]
    fn uri_with_query_matches_doorkeeper() {
        // Outputs of `Doorkeeper::OAuth::Authorization::URIBuilder.uri_with_query`.
        let parameters = [
            ("error", Some("access_denied".to_owned())),
            ("error_description", Some("d e".to_owned())),
            ("state", Some("s".to_owned())),
        ];
        for (url, expected) in [
            (
                "https://app.example/cb?x=1&x=2&y&z=a%20b#frag",
                "https://app.example/cb?x=1&x=2&z=a+b&error=access_denied&error_description=d+e&state=s#frag",
            ),
            (
                "https://app.example/cb",
                "https://app.example/cb?error=access_denied&error_description=d+e&state=s",
            ),
            (
                "https://app.example/cb?state=old&error=",
                "https://app.example/cb?state=s&error=access_denied&error_description=d+e",
            ),
            (
                "myapp://cb?a=1",
                "myapp://cb?a=1&error=access_denied&error_description=d+e&state=s",
            ),
        ] {
            assert_eq!(uri_with_query(url, &parameters).as_deref(), Ok(expected), "{url}");
        }
        assert!(uri_with_query("urn:ietf:wg:oauth:2.0:oob", &parameters).is_err());
    }

    use super::*;

    #[test]
    fn the_configured_scope_set_is_the_default_plus_the_optional_ones() {
        let scopes = server_scopes();
        assert_eq!(scopes.len(), 47);
        assert_eq!(scopes[0], "read");
        assert!(scopes.contains(&"admin:write:canonical_email_blocks".to_owned()));
        assert_eq!(default_scopes_string(), "read");
    }

    #[test]
    fn a_scope_string_is_deduplicated_in_order() {
        assert_eq!(
            scopes_from_string("read write read"),
            vec!["read".to_owned(), "write".to_owned()]
        );
        assert!(scopes_match_configured("read write:statuses"));
        assert!(!scopes_match_configured("read invalid:scope"));
        assert!(!scopes_match_configured(""));
        assert!(!scopes_match_configured("read\nwrite"));
    }

    #[test]
    fn the_oob_uris_bypass_every_uri_rule() {
        assert!(validate_redirect_uri("urn:ietf:wg:oauth:2.0:oob").is_empty());
        assert!(validate_redirect_uri("urn:ietf:wg:oauth:2.0:oob:auto").is_empty());
    }

    #[test]
    fn a_blank_redirect_uri_is_rejected_under_the_authorization_code_flow() {
        assert!(!allow_blank_redirect_uri());
        assert_eq!(validate_redirect_uri(""), vec![RedirectUriError::Blank]);
        assert_eq!(validate_redirect_uri("  "), vec![RedirectUriError::Blank]);
    }

    #[test]
    fn authorization_redirects_match_registered_queries_and_loopback_ports() {
        assert!(redirect_uri_matches(
            "https://app.example/callback?b=2&a=1",
            "https://app.example/callback?a=1&b=2"
        ));
        assert!(!redirect_uri_matches(
            "https://app.example/callback?a=1",
            "https://app.example/callback?a=2"
        ));
        assert!(redirect_uri_matches(
            "http://127.0.0.1:49152/callback",
            "http://127.0.0.1:3000/callback"
        ));
        assert!(!redirect_uri_matches(
            "https://app.example:49152/callback",
            "https://app.example:3000/callback"
        ));
    }

    #[test]
    fn each_uri_rule_fires_on_its_own_shape() {
        assert!(validate_redirect_uri("https://app.example/callback").is_empty());
        assert_eq!(
            validate_redirect_uri("javascript:alert(1)"),
            vec![
                RedirectUriError::ForbiddenUri,
                RedirectUriError::UnspecifiedScheme
            ]
        );
        assert_eq!(
            validate_redirect_uri("https://app.example/callback#frag"),
            vec![RedirectUriError::FragmentPresent]
        );
        assert_eq!(
            validate_redirect_uri("/relative"),
            vec![RedirectUriError::RelativeUri]
        );
        assert_eq!(
            validate_redirect_uri("http:///no-host"),
            vec![RedirectUriError::InvalidUri]
        );
    }

    #[test]
    fn every_uri_in_a_newline_list_is_checked() {
        assert_eq!(
            validate_redirect_uri("https://a.example/x\nhttps://b.example/y"),
            Vec::new()
        );
        assert_eq!(
            validate_redirect_uri("https://a.example/x\n/relative"),
            vec![RedirectUriError::RelativeUri]
        );
        assert_eq!(
            redirect_uri_value(None, &["a".to_owned(), "b".to_owned()]),
            "a\nb"
        );
        assert_eq!(redirect_uri_value(Some("a"), &[]), "a");
    }
}
