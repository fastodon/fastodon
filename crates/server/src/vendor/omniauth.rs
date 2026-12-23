use crate::config::Env;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasConfig {
    pub base_url: String,
    pub login_path: String,
    pub validation_path: String,
    pub callback_url: String,
    pub uid_field: String,
    pub name_key: String,
    pub email_key: String,
    pub first_name_key: String,
    pub last_name_key: String,
    pub image_key: String,
    pub assume_email_is_verified: bool,
    pub disable_ssl_verification: bool,
    pub ca_path: Option<String>,
}

impl CasConfig {
    pub fn from_env(env: &Env, default_callback_url: &str) -> Option<Self> {
        if !crate::config::env::is_true(env, "CAS_ENABLED") {
            return None;
        }
        let base_url = if let Some(url) = crate::config::env::presence(env, "CAS_URL") {
            url.trim_end_matches('/').to_owned()
        } else {
            let host = crate::config::env::presence(env, "CAS_HOST")?;
            let scheme = if crate::config::env::get(env, "CAS_SSL") == Some("false") {
                "http"
            } else {
                "https"
            };
            let port = crate::config::env::presence(env, "CAS_PORT")
                .map(|port| format!(":{port}"))
                .unwrap_or_default();
            format!("{scheme}://{host}{port}")
        };
        Some(Self {
            base_url,
            login_path: value_or(env, "CAS_LOGIN_URL", "/login"),
            validation_path: value_or(env, "CAS_VALIDATE_URL", "/serviceValidate"),
            callback_url: crate::config::env::presence(env, "CAS_CALLBACK_URL")
                .unwrap_or(default_callback_url)
                .to_owned(),
            uid_field: value_or(env, "CAS_UID_FIELD", "user"),
            name_key: value_or(env, "CAS_NAME_KEY", "name"),
            email_key: value_or(env, "CAS_EMAIL_KEY", "email"),
            first_name_key: value_or(env, "CAS_FIRST_NAME_KEY", "firstname"),
            last_name_key: value_or(env, "CAS_LAST_NAME_KEY", "lastname"),
            image_key: value_or(env, "CAS_IMAGE_KEY", "image"),
            assume_email_is_verified: crate::config::env::is_true(
                env,
                "CAS_SECURITY_ASSUME_EMAIL_IS_VERIFIED",
            ),
            disable_ssl_verification: crate::config::env::is_true(
                env,
                "CAS_DISABLE_SSL_VERIFICATION",
            ),
            ca_path: crate::config::env::presence(env, "CAS_CA_PATH").map(str::to_owned),
        })
    }

    pub fn login_url(&self) -> String {
        crate::config::routes::with_query(
            &self.endpoint(&self.login_path),
            &[("service", Some(self.callback_url.clone()))],
        )
    }

    pub fn validation_url(&self, ticket: &str) -> String {
        crate::config::routes::with_query(
            &self.endpoint(&self.validation_path),
            &[
                ("service", Some(self.callback_url.clone())),
                ("ticket", Some(ticket.to_owned())),
            ],
        )
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }
}

fn value_or(env: &Env, key: &str, default: &str) -> String {
    crate::config::env::presence(env, key)
        .unwrap_or(default)
        .to_owned()
}

pub fn cas_auth(config: &CasConfig, xml: &str) -> Option<crate::models::user_auth::OmniauthAuth> {
    let document = crate::vendor::ox_load::load_hash_no_attrs(xml).ok()??;
    let success = document
        .get("serviceResponse")?
        .get("authenticationSuccess")?;
    let object = success.as_object()?;
    let attributes = object
        .get("attributes")
        .and_then(serde_json::Value::as_object);
    let string = |key: &str| {
        object
            .get(key)
            .or_else(|| attributes.and_then(|values| values.get(key)))
            .and_then(last_string)
    };
    let uid_value = object
        .get(&config.uid_field)
        .or_else(|| attributes.and_then(|values| values.get(&config.uid_field)))?;
    let eole_uid = eole_uid(uid_value);
    let uid = eole_uid
        .as_ref()
        .and_then(|values| values.first())
        .and_then(|value| value.uid.as_deref().or(value.user.as_deref()))
        .or_else(|| last_string(uid_value))?
        .to_owned();
    Some(crate::models::user_auth::OmniauthAuth {
        provider: "cas".to_owned(),
        uid,
        eole_uid,
        info: crate::models::user_auth::OmniauthInfo {
            email: string(&config.email_key).map(str::to_owned),
            image: string(&config.image_key).map(str::to_owned),
            name: string(&config.name_key).map(str::to_owned),
            first_name: string(&config.first_name_key).map(str::to_owned),
            last_name: string(&config.last_name_key).map(str::to_owned),
            ..Default::default()
        },
        assume_email_is_verified: config.assume_email_is_verified,
    })
}

fn eole_uid(value: &serde_json::Value) -> Option<Vec<crate::models::user_auth::EoleUid>> {
    let values = value.as_array()?;
    let parsed: Vec<_> = values
        .iter()
        .filter_map(serde_json::Value::as_object)
        .map(|value| crate::models::user_auth::EoleUid {
            uid: value.get("uid").and_then(last_string).map(str::to_owned),
            user: value.get("user").and_then(last_string).map(str::to_owned),
        })
        .collect();
    (!parsed.is_empty()).then_some(parsed)
}

fn last_string(value: &serde_json::Value) -> Option<&str> {
    match value {
        serde_json::Value::String(value) => Some(value),
        serde_json::Value::Array(values) => values.last().and_then(last_string),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamlConfig {
    pub acs_url: String,
    pub issuer: String,
    pub idp_sso_url: String,
    pub idp_cert: Option<String>,
    pub idp_fingerprint: Option<String>,
    pub name_id_format: Option<String>,
    pub certificate: Option<String>,
    pub private_key: Option<String>,
    pub want_assertions_signed: bool,
    pub want_assertions_encrypted: bool,
    pub assume_email_is_verified: bool,
    pub uid_attribute: Option<String>,
    pub allowed_clock_drift: i64,
    pub attributes: std::collections::HashMap<String, Vec<String>>,
    /// `idp_sso_service_url_runtime_params`: request parameter, then the name it is sent under.
    pub runtime_params: Vec<(String, String)>,
}

/// `saml_target_params` in `config/initializers/3_omniauth.rb`, which stops the boot on an error.
pub fn saml_target_params(env: &Env) -> Result<Vec<(String, String)>, String> {
    const MESSAGE: &str =
        "SAML_IDP_SSO_TARGET_PARAMS must be a JSON object mapping parameter names to strings";
    let Some(value) = env.get("SAML_IDP_SSO_TARGET_PARAMS") else {
        return Ok(Vec::new());
    };
    match serde_json::from_str(value) {
        Ok(serde_json::Value::Object(map)) => map
            .into_iter()
            .map(|(key, value)| match value {
                serde_json::Value::String(value) => Ok((key, value)),
                _ => Err(MESSAGE.to_owned()),
            })
            .collect(),
        _ => Err(MESSAGE.to_owned()),
    }
}

/// `CGI.escape`
fn cgi_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b' ' => out.push('+'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(char::from(byte))
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

impl SamlConfig {
    pub fn from_env(env: &Env, default_acs_url: &str, default_issuer: &str) -> Option<Self> {
        if !crate::config::env::is_true(env, "SAML_ENABLED") {
            return None;
        }
        let mut attributes = std::collections::HashMap::from([
            ("full_name".to_owned(), vec!["name".to_owned()]),
            (
                "email".to_owned(),
                vec!["email".to_owned(), "mail".to_owned()],
            ),
            (
                "first_name".to_owned(),
                vec![
                    "first_name".to_owned(),
                    "firstname".to_owned(),
                    "firstName".to_owned(),
                ],
            ),
            (
                "last_name".to_owned(),
                vec![
                    "last_name".to_owned(),
                    "lastname".to_owned(),
                    "lastName".to_owned(),
                ],
            ),
        ]);
        for (field, key) in [
            ("uid", "SAML_ATTRIBUTES_STATEMENTS_UID"),
            ("email", "SAML_ATTRIBUTES_STATEMENTS_EMAIL"),
            ("full_name", "SAML_ATTRIBUTES_STATEMENTS_FULL_NAME"),
            ("first_name", "SAML_ATTRIBUTES_STATEMENTS_FIRST_NAME"),
            ("last_name", "SAML_ATTRIBUTES_STATEMENTS_LAST_NAME"),
            ("verified", "SAML_ATTRIBUTES_STATEMENTS_VERIFIED"),
            (
                "verified_email",
                "SAML_ATTRIBUTES_STATEMENTS_VERIFIED_EMAIL",
            ),
        ] {
            if let Some(value) = crate::config::env::presence(env, key) {
                attributes.insert(field.to_owned(), vec![value.to_owned()]);
            }
        }
        Some(Self {
            acs_url: crate::config::env::presence(env, "SAML_ACS_URL")
                .unwrap_or(default_acs_url)
                .to_owned(),
            issuer: crate::config::env::presence(env, "SAML_ISSUER")
                .unwrap_or(default_issuer)
                .to_owned(),
            idp_sso_url: crate::config::env::presence(env, "SAML_IDP_SSO_TARGET_URL")?.to_owned(),
            idp_cert: crate::config::env::presence(env, "SAML_IDP_CERT").map(str::to_owned),
            idp_fingerprint: crate::config::env::presence(env, "SAML_IDP_CERT_FINGERPRINT")
                .map(str::to_owned),
            name_id_format: crate::config::env::presence(env, "SAML_NAME_IDENTIFIER_FORMAT")
                .map(str::to_owned),
            certificate: crate::config::env::presence(env, "SAML_CERT").map(str::to_owned),
            private_key: crate::config::env::presence(env, "SAML_PRIVATE_KEY").map(str::to_owned),
            want_assertions_signed: crate::config::env::is_true(
                env,
                "SAML_SECURITY_WANT_ASSERTION_SIGNED",
            ),
            want_assertions_encrypted: crate::config::env::is_true(
                env,
                "SAML_SECURITY_WANT_ASSERTION_ENCRYPTED",
            ),
            assume_email_is_verified: crate::config::env::is_true(
                env,
                "SAML_SECURITY_ASSUME_EMAIL_IS_VERIFIED",
            ),
            uid_attribute: crate::config::env::presence(env, "SAML_UID_ATTRIBUTE")
                .map(str::to_owned),
            allowed_clock_drift: crate::config::env::presence(env, "SAML_ALLOWED_CLOCK_DRIFT")
                .and_then(|value| value.parse().ok())
                .unwrap_or(0),
            attributes,
            runtime_params: saml_target_params(env).unwrap_or_default(),
        })
    }
}

fn saml_entities(
    config: &SamlConfig,
    idp_issuer: &str,
    signing_certs: Vec<String>,
) -> Result<(samlet::raw::ServiceProvider, samlet::raw::IdentityProvider), String> {
    use samlet::raw::metadata::{Endpoint, IdpMetadataConfig, SpMetadataConfig};
    use samlet::raw::{Binding, EntitySetting, IdentityProvider, ServiceProvider};

    let mut sp_setting = EntitySetting::default();
    sp_setting.private_key = config.private_key.clone();
    sp_setting.signing_cert = config.certificate.clone();
    sp_setting.enc_private_key = config.private_key.clone();
    sp_setting.is_assertion_encrypted = config.want_assertions_encrypted;
    sp_setting.want_assertions_signed = config.want_assertions_signed;
    sp_setting.clock_drifts = (
        config.allowed_clock_drift.saturating_mul(1000),
        config.allowed_clock_drift.saturating_mul(1000),
    );
    let sp = ServiceProvider::from_config(
        &SpMetadataConfig {
            entity_id: config.issuer.clone(),
            signing_certs: config.certificate.clone().into_iter().collect(),
            encrypt_certs: config.certificate.clone().into_iter().collect(),
            authn_requests_signed: false,
            want_assertions_signed: config.want_assertions_signed,
            name_id_format: config.name_id_format.clone().into_iter().collect(),
            assertion_consumer_service: vec![Endpoint::new(Binding::Post, &config.acs_url)],
            ..Default::default()
        },
        sp_setting,
    )
    .map_err(|error| error.to_string())?;
    let mut idp_setting = EntitySetting::default();
    idp_setting.want_authn_requests_signed = false;
    let idp = IdentityProvider::from_config(
        &IdpMetadataConfig {
            entity_id: idp_issuer.to_owned(),
            signing_certs,
            want_authn_requests_signed: false,
            single_sign_on_service: vec![Endpoint::new(Binding::Redirect, &config.idp_sso_url)],
            ..Default::default()
        },
        idp_setting,
    )
    .map_err(|error| error.to_string())?;
    Ok((sp, idp))
}

pub fn saml_authorization_url(
    config: &SamlConfig,
    session: &mut crate::support::action_dispatch::session::Session,
    params: &crate::vendor::action_controller::Parameters,
) -> Result<String, String> {
    let certs = config.idp_cert.clone().into_iter().collect();
    let (sp, idp) = saml_entities(config, &config.idp_sso_url, certs)?;
    let request = sp
        .create_login_request(&idp, samlet::raw::Binding::Redirect, None)
        .map_err(|error| error.to_string())?;
    session.set("saml.request_id", serde_json::Value::String(request.id));
    // `additional_params_for_authn_request`, appended by `Authrequest#create`.
    let mut url = request.context;
    for (request_key, mapped_key) in &config.runtime_params {
        if let Some(value) = params.get(request_key).and_then(serde_json::Value::as_str) {
            url.push_str(&format!("&{mapped_key}={}", cgi_escape(value)));
        }
    }
    Ok(url)
}

pub fn saml_auth(
    config: &SamlConfig,
    response: &str,
    session: &mut crate::support::action_dispatch::session::Session,
) -> Result<crate::models::user_auth::OmniauthAuth, String> {
    let (issuer, embedded_cert) = saml_response_identity(response)?;
    let signing_certs = if let Some(cert) = &config.idp_cert {
        vec![cert.clone()]
    } else if let (Some(expected), Some(cert)) = (&config.idp_fingerprint, embedded_cert) {
        let der = openssl::x509::X509::from_der(
            &openssl::base64::decode_block(
                &cert
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>(),
            )
            .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?
        .to_der()
        .map_err(|error| error.to_string())?;
        let actual = crate::vendor::hex::upper(&openssl::sha::sha1(&der));
        let expected = expected
            .chars()
            .filter(|character| character.is_ascii_hexdigit())
            .collect::<String>()
            .to_uppercase();
        if actual != expected {
            return Err("SAML certificate fingerprint mismatch".to_owned());
        }
        vec![cert]
    } else {
        return Err("missing SAML identity provider certificate".to_owned());
    };
    let (sp, idp) = saml_entities(config, &issuer, signing_certs)?;
    let request_id = session
        .delete("saml.request_id")
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| "missing SAML request ID".to_owned())?;
    let result = sp
        .parse_login_response_with_request_id(
            &idp,
            samlet::raw::Binding::Post,
            &samlet::raw::HttpRequest::post(vec![("SAMLResponse".to_owned(), response.to_owned())]),
            &request_id,
        )
        .map_err(|error| error.to_string())?;
    let attribute = |field: &str| {
        config.attributes.get(field).and_then(|names| {
            names
                .iter()
                .find_map(|name| result.extract.get(&format!("attributes.{name}")))
                .and_then(saml_string)
        })
    };
    let uid = if let Some(name) = &config.uid_attribute {
        result
            .extract
            .get(&format!("attributes.{name}"))
            .and_then(saml_string)
            .ok_or_else(|| format!("SAML response missing '{name}' attribute"))?
    } else {
        result
            .extract
            .get_str("nameID")
            .ok_or_else(|| "missing SAML NameID".to_owned())?
    }
    .to_owned();
    let verified = crate::vendor::active_model::truthy(attribute("verified"));
    Ok(crate::models::user_auth::OmniauthAuth {
        provider: "saml".to_owned(),
        uid,
        eole_uid: None,
        info: crate::models::user_auth::OmniauthInfo {
            email: attribute("email").map(str::to_owned),
            verified_email: attribute("verified_email").map(str::to_owned),
            verified,
            full_name: attribute("full_name").map(str::to_owned),
            first_name: attribute("first_name").map(str::to_owned),
            last_name: attribute("last_name").map(str::to_owned),
            ..Default::default()
        },
        assume_email_is_verified: config.assume_email_is_verified,
    })
}

fn saml_string(value: &samlet::util::Value) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value.as_array().and_then(|values| values.first()?.as_str()))
}

fn saml_response_identity(response: &str) -> Result<(String, Option<String>), String> {
    let bytes = openssl::base64::decode_block(response).map_err(|error| error.to_string())?;
    let xml = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    let document = crate::vendor::xml::Document::parse(&xml, crate::vendor::xml::Mode::Strict)
        .map_err(|_| "invalid SAML response XML".to_owned())?;
    let mut issuer = None;
    let mut cert = None;
    let mut nodes = vec![document.root()];
    while let Some(node) = nodes.pop() {
        let local = node.local_name();
        if local == "Issuer" && issuer.is_none() {
            issuer = Some(node.text_content());
        }
        if local == "X509Certificate" && cert.is_none() {
            cert = Some(node.text_content());
        }
        nodes.extend(node.child_elements());
    }
    Ok((
        issuer.ok_or_else(|| "missing SAML issuer".to_owned())?,
        cert,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcConfig {
    pub issuer: String,
    pub discovery: bool,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub authorization_endpoint: Option<String>,
    pub token_endpoint: Option<String>,
    pub userinfo_endpoint: Option<String>,
    pub jwks_uri: Option<String>,
    pub scopes: Vec<String>,
    pub response_type: String,
    pub response_mode: Option<String>,
    pub display: Option<String>,
    pub prompt: Option<String>,
    pub pkce: bool,
    pub send_nonce: bool,
    pub send_scope_to_token_endpoint: bool,
    pub uid_field: String,
    pub client_auth_method: Option<String>,
    pub end_session_endpoint: Option<String>,
    pub post_logout_redirect_uri: Option<String>,
    pub assume_email_is_verified: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
struct OidcAdditionalClaims {
    #[serde(flatten)]
    values: serde_json::Map<String, serde_json::Value>,
}

impl openidconnect::AdditionalClaims for OidcAdditionalClaims {}

type OidcIdToken = openidconnect::IdToken<
    OidcAdditionalClaims,
    openidconnect::core::CoreGenderClaim,
    openidconnect::core::CoreJweContentEncryptionAlgorithm,
    openidconnect::core::CoreJwsSigningAlgorithm,
>;

impl OidcConfig {
    pub fn from_env(env: &Env, default_redirect_uri: &str) -> Option<Self> {
        if !crate::config::env::is_true(env, "OIDC_ENABLED") {
            return None;
        }
        let scheme = crate::config::env::get(env, "OIDC_HTTP_SCHEME").unwrap_or("https");
        let host = crate::config::env::presence(env, "OIDC_HOST");
        let port = crate::config::env::presence(env, "OIDC_PORT");
        let origin = host.map(|host| match port {
            Some(port) => format!("{scheme}://{host}:{port}"),
            None => format!("{scheme}://{host}"),
        });
        let issuer = crate::config::env::presence(env, "OIDC_ISSUER")
            .map(str::to_owned)
            .or_else(|| origin.clone())?;
        let endpoint = |key: &str, default: &str| {
            crate::config::env::presence(env, key)
                .map(str::to_owned)
                .or_else(|| origin.as_ref().map(|origin| format!("{origin}{default}")))
        };
        let scopes = crate::config::env::presence(env, "OIDC_SCOPE")?
            .split(',')
            .map(str::to_owned)
            .collect();
        Some(Self {
            issuer,
            discovery: crate::config::env::is_true(env, "OIDC_DISCOVERY"),
            client_id: crate::config::env::presence(env, "OIDC_CLIENT_ID")?.to_owned(),
            client_secret: crate::config::env::presence(env, "OIDC_CLIENT_SECRET")?.to_owned(),
            redirect_uri: crate::config::env::presence(env, "OIDC_REDIRECT_URI")
                .unwrap_or(default_redirect_uri)
                .to_owned(),
            authorization_endpoint: endpoint("OIDC_AUTH_ENDPOINT", "/authorize"),
            token_endpoint: endpoint("OIDC_TOKEN_ENDPOINT", "/token"),
            userinfo_endpoint: endpoint("OIDC_USER_INFO_ENDPOINT", "/userinfo"),
            jwks_uri: endpoint("OIDC_JWKS_URI", "/jwk"),
            scopes,
            response_type: crate::config::env::presence(env, "OIDC_RESPONSE_TYPE")
                .unwrap_or("code")
                .to_owned(),
            response_mode: crate::config::env::presence(env, "OIDC_RESPONSE_MODE")
                .map(str::to_owned),
            display: crate::config::env::presence(env, "OIDC_DISPLAY").map(str::to_owned),
            prompt: crate::config::env::presence(env, "OIDC_PROMPT").map(str::to_owned),
            pkce: crate::config::env::is_true(env, "OIDC_USE_PKCE"),
            send_nonce: crate::config::env::get(env, "OIDC_SEND_NONCE") != Some("false"),
            send_scope_to_token_endpoint: crate::config::env::get(
                env,
                "OIDC_SEND_SCOPE_TO_TOKEN_ENDPOINT",
            ) != Some("false"),
            uid_field: crate::config::env::presence(env, "OIDC_UID_FIELD")
                .unwrap_or("sub")
                .to_owned(),
            client_auth_method: crate::config::env::presence(env, "OIDC_CLIENT_AUTH_METHOD")
                .map(str::to_owned),
            end_session_endpoint: crate::config::env::presence(env, "OIDC_END_SESSION_ENDPOINT")
                .map(str::to_owned),
            post_logout_redirect_uri: crate::config::env::presence(
                env,
                "OIDC_IDP_LOGOUT_REDIRECT_URI",
            )
            .map(str::to_owned),
            assume_email_is_verified: crate::config::env::is_true(
                env,
                "OIDC_SECURITY_ASSUME_EMAIL_IS_VERIFIED",
            ),
        })
    }
}

#[derive(Debug, serde::Deserialize)]
struct OidcDiscovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    userinfo_endpoint: String,
    jwks_uri: String,
    end_session_endpoint: Option<String>,
}

#[derive(Debug, Clone)]
struct OidcEndpoints {
    authorization: String,
    token: String,
    userinfo: String,
    jwks: String,
    end_session: Option<String>,
}

async fn oidc_endpoints(
    config: &OidcConfig,
    http: &reqwest::Client,
) -> Result<OidcEndpoints, String> {
    if config.discovery {
        let url = format!(
            "{}/.well-known/openid-configuration",
            config.issuer.trim_end_matches('/')
        );
        let response = http
            .get(url)
            .send()
            .await
            .map_err(|error| error.to_string())?
            .error_for_status()
            .map_err(|error| error.to_string())?;
        let discovered: OidcDiscovery =
            serde_json::from_slice(&response.bytes().await.map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        if discovered.issuer != config.issuer {
            return Err("issuer mismatch".to_owned());
        }
        return Ok(OidcEndpoints {
            authorization: discovered.authorization_endpoint,
            token: discovered.token_endpoint,
            userinfo: discovered.userinfo_endpoint,
            jwks: discovered.jwks_uri,
            end_session: discovered.end_session_endpoint,
        });
    }
    Ok(OidcEndpoints {
        authorization: config
            .authorization_endpoint
            .clone()
            .ok_or_else(|| "missing authorization endpoint".to_owned())?,
        token: config
            .token_endpoint
            .clone()
            .ok_or_else(|| "missing token endpoint".to_owned())?,
        userinfo: config
            .userinfo_endpoint
            .clone()
            .ok_or_else(|| "missing userinfo endpoint".to_owned())?,
        jwks: config
            .jwks_uri
            .clone()
            .ok_or_else(|| "missing jwks endpoint".to_owned())?,
        end_session: config.end_session_endpoint.clone(),
    })
}

/// Sends openidconnect's token request with the same reqwest as the other OIDC calls.
/// openidconnect's built-in client is reqwest 0.12 on rustls, which would put a second
/// HTTP and TLS stack in the binary. The client is owned (a clone is a reference count) so the
/// future borrows nothing, which keeps the handler's future `Send`.
async fn oidc_send(
    http: reqwest::Client,
    request: openidconnect::HttpRequest,
) -> Result<openidconnect::HttpResponse, openidconnect::HttpClientError<reqwest::Error>> {
    let response = http
        .execute(request.try_into().map_err(Box::new)?)
        .await
        .map_err(Box::new)?;
    let mut builder = openidconnect::http::Response::builder()
        .status(response.status())
        .version(response.version());
    for (name, value) in response.headers() {
        builder = builder.header(name, value);
    }
    builder
        .body(response.bytes().await.map_err(Box::new)?.to_vec())
        .map_err(openidconnect::HttpClientError::Http)
}

type OidcClient = openidconnect::core::CoreClient<
    openidconnect::EndpointSet,
    openidconnect::EndpointNotSet,
    openidconnect::EndpointNotSet,
    openidconnect::EndpointNotSet,
    openidconnect::EndpointSet,
    openidconnect::EndpointNotSet,
>;

async fn oidc_client(
    config: &OidcConfig,
    http: &reqwest::Client,
) -> Result<(OidcClient, OidcEndpoints), String> {
    let endpoints = oidc_endpoints(config, http).await?;
    let response = http
        .get(&endpoints.jwks)
        .send()
        .await
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?;
    let jwks: openidconnect::core::CoreJsonWebKeySet =
        serde_json::from_slice(&response.bytes().await.map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    let client = openidconnect::core::CoreClient::new(
        openidconnect::ClientId::new(config.client_id.clone()),
        openidconnect::IssuerUrl::new(config.issuer.clone()).map_err(|error| error.to_string())?,
        jwks,
    )
    .set_client_secret(openidconnect::ClientSecret::new(
        config.client_secret.clone(),
    ))
    .set_auth_type(match config.client_auth_method.as_deref() {
        Some("post") | Some("client_secret_post") => openidconnect::AuthType::RequestBody,
        _ => openidconnect::AuthType::BasicAuth,
    })
    .set_auth_uri(
        openidconnect::AuthUrl::new(endpoints.authorization.clone())
            .map_err(|error| error.to_string())?,
    )
    .set_token_uri(
        openidconnect::TokenUrl::new(endpoints.token.clone()).map_err(|error| error.to_string())?,
    )
    .set_redirect_uri(
        openidconnect::RedirectUrl::new(config.redirect_uri.clone())
            .map_err(|error| error.to_string())?,
    );
    Ok((client, endpoints))
}

pub async fn oidc_authorization_url(
    config: &OidcConfig,
    session: &mut crate::support::action_dispatch::session::Session,
) -> Result<String, String> {
    use openidconnect::{AuthenticationFlow, CsrfToken, Nonce, Scope};

    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let (client, _) = oidc_client(config, &http).await?;
    let (challenge, verifier) = if config.pkce {
        let verifier = openidconnect::PkceCodeVerifier::new(crate::vendor::secure_random::hex(64));
        let challenge = openidconnect::PkceCodeChallenge::from_code_verifier_sha256(&verifier);
        (Some(challenge), Some(verifier))
    } else {
        (None, None)
    };
    let flow = match config.response_type.as_str() {
        "code" => AuthenticationFlow::<openidconnect::core::CoreResponseType>::AuthorizationCode,
        "id_token" => AuthenticationFlow::<openidconnect::core::CoreResponseType>::Implicit(false),
        _ => return Err("unsupported response type".to_owned()),
    };
    if config.pkce && config.response_type != "code" {
        return Err("PKCE requires authorization code response type".to_owned());
    }
    let mut request = client.authorize_url(flow, CsrfToken::new_random, Nonce::new_random);
    for scope in &config.scopes {
        request = request.add_scope(Scope::new(scope.clone()));
    }
    if let Some(mode) = &config.response_mode {
        request = request.add_extra_param("response_mode", mode);
    }
    if let Some(display) = &config.display {
        request = request.add_extra_param("display", display);
    }
    if let Some(prompt) = &config.prompt {
        request = request.add_extra_param("prompt", prompt);
    }
    if let Some(challenge) = challenge {
        request = request.set_pkce_challenge(challenge);
    }
    let (url, state, nonce) = request.url();
    session.set(
        "omniauth.state",
        serde_json::Value::String(state.secret().clone()),
    );
    session.set(
        "omniauth.nonce",
        serde_json::Value::String(nonce.secret().clone()),
    );
    if let Some(verifier) = verifier {
        session.set(
            "omniauth.pkce.verifier",
            serde_json::Value::String(verifier.secret().clone()),
        );
    }
    let mut url = url;
    if !config.send_nonce {
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(key, _)| key != "nonce")
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        url.query_pairs_mut().clear().extend_pairs(pairs);
    }
    Ok(url.to_string())
}

pub async fn oidc_auth(
    config: &OidcConfig,
    params: &serde_json::Value,
    session: &mut crate::support::action_dispatch::session::Session,
) -> Result<crate::models::user_auth::OmniauthAuth, String> {
    use openidconnect::{AccessTokenHash, AuthorizationCode, OAuth2TokenResponse, TokenResponse};

    if params.get("error").is_some() {
        return Err("provider rejected authentication".to_owned());
    }
    let state = params
        .get("state")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "missing state".to_owned())?;
    let expected_state = session
        .delete("omniauth.state")
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| "missing stored state".to_owned())?;
    if state.len() != expected_state.len()
        || !openssl::memcmp::eq(state.as_bytes(), expected_state.as_bytes())
    {
        return Err("invalid state".to_owned());
    }
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let (client, endpoints) = oidc_client(config, &http).await?;
    if config.response_type == "id_token" {
        let encoded = params
            .get("id_token")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "missing ID token".to_owned())?;
        let id_token: OidcIdToken = encoded
            .parse()
            .map_err(|error: serde_json::Error| error.to_string())?;
        let nonce = session
            .delete("omniauth.nonce")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(|| "missing nonce".to_owned())?;
        let verifier = client.id_token_verifier();
        let nonce = openidconnect::Nonce::new(nonce);
        let claims = if config.send_nonce {
            id_token
                .claims(&verifier, &nonce)
                .map_err(|error| error.to_string())?
        } else {
            id_token
                .claims(&verifier, |_: Option<&openidconnect::Nonce>| Ok(()))
                .map_err(|error| error.to_string())?
        };
        let raw = serde_json::to_value(claims)
            .map_err(|error| error.to_string())?
            .as_object()
            .cloned()
            .unwrap_or_default();
        return oidc_auth_from_raw(config, raw);
    }
    if config.response_type != "code" {
        return Err("unsupported response type".to_owned());
    }
    let code = params
        .get("code")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "missing code".to_owned())?;
    let mut exchange = client.exchange_code(AuthorizationCode::new(code.to_owned()));
    if config.pkce {
        let verifier = session
            .delete("omniauth.pkce.verifier")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(|| "missing PKCE verifier".to_owned())?;
        exchange = exchange.set_pkce_verifier(openidconnect::PkceCodeVerifier::new(verifier));
    }
    if config.send_scope_to_token_endpoint {
        exchange = exchange.add_extra_param("scope", config.scopes.join(" "));
    }
    let send = |request| oidc_send(http.clone(), request);
    let token = exchange
        .request_async(&send)
        .await
        .map_err(|error| error.to_string())?;
    let id_token = token
        .id_token()
        .ok_or_else(|| "missing ID token".to_owned())?;
    let verifier = client.id_token_verifier();
    let nonce = session
        .delete("omniauth.nonce")
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| "missing nonce".to_owned())?;
    let claims = if config.send_nonce {
        id_token
            .claims(&verifier, &openidconnect::Nonce::new(nonce))
            .map_err(|error| error.to_string())?
    } else {
        id_token
            .claims(&verifier, |_: Option<&openidconnect::Nonce>| Ok(()))
            .map_err(|error| error.to_string())?
    };
    if let Some(expected_hash) = claims.access_token_hash() {
        let actual_hash = AccessTokenHash::from_token(
            token.access_token(),
            id_token.signing_alg().map_err(|error| error.to_string())?,
            id_token
                .signing_key(&verifier)
                .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        if actual_hash != *expected_hash {
            return Err("access token hash mismatch".to_owned());
        }
    }
    let response = http
        .get(&endpoints.userinfo)
        .bearer_auth(token.access_token().secret())
        .send()
        .await
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?;
    let userinfo: serde_json::Value =
        serde_json::from_slice(&response.bytes().await.map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    if userinfo.get("sub").and_then(serde_json::Value::as_str) != Some(claims.subject().as_str()) {
        return Err("userinfo subject mismatch".to_owned());
    }
    let mut raw = userinfo.as_object().cloned().unwrap_or_default();
    if let Some(id_claims) = serde_json::to_value(claims)
        .map_err(|error| error.to_string())?
        .as_object()
    {
        raw.extend(id_claims.clone());
    }
    oidc_auth_from_raw(config, raw)
}

fn oidc_auth_from_raw(
    config: &OidcConfig,
    raw: serde_json::Map<String, serde_json::Value>,
) -> Result<crate::models::user_auth::OmniauthAuth, String> {
    let value = |key: &str| raw.get(key).and_then(serde_json::Value::as_str);
    let uid = value(&config.uid_field)
        .or_else(|| value("sub"))
        .ok_or_else(|| "missing uid".to_owned())?
        .to_owned();
    Ok(crate::models::user_auth::OmniauthAuth {
        provider: "openid_connect".to_owned(),
        uid,
        eole_uid: None,
        info: crate::models::user_auth::OmniauthInfo {
            email: value("email").map(str::to_owned),
            email_verified: raw
                .get("email_verified")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            image: value("picture").map(str::to_owned),
            name: value("name").map(str::to_owned),
            first_name: value("given_name").map(str::to_owned),
            last_name: value("family_name").map(str::to_owned),
            ..Default::default()
        },
        assume_email_is_verified: config.assume_email_is_verified,
    })
}

pub async fn oidc_logout_url(config: &OidcConfig) -> Result<Option<String>, String> {
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let endpoints = oidc_endpoints(config, &http).await?;
    let Some(endpoint) = endpoints.end_session else {
        return Ok(None);
    };
    let url = if let Some(redirect) = &config.post_logout_redirect_uri {
        crate::config::routes::with_query(
            &endpoint,
            &[("post_logout_redirect_uri", Some(redirect.clone()))],
        )
    } else {
        endpoint
    };
    Ok(Some(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cas_configuration_and_namespaced_success_are_normalized() {
        let env = [
            ("CAS_ENABLED", "true"),
            ("CAS_URL", "https://cas.example/cas/"),
            ("CAS_SECURITY_ASSUME_EMAIL_IS_VERIFIED", "true"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        let config =
            CasConfig::from_env(&env, "https://social.example/auth/auth/cas/callback").unwrap();
        assert_eq!(
            config.login_url(),
            "https://cas.example/cas/login?service=https%3A%2F%2Fsocial.example%2Fauth%2Fauth%2Fcas%2Fcallback"
        );
        let auth = cas_auth(
            &config,
            "<cas:serviceResponse xmlns:cas=\"urn:oasis:names:tc:SAML:2.0:protocol\"><cas:authenticationSuccess><cas:user>alice</cas:user><cas:attributes><cas:email>alice@example.com</cas:email><cas:name>Alice</cas:name></cas:attributes></cas:authenticationSuccess></cas:serviceResponse>",
        )
        .unwrap();
        assert_eq!(auth.uid, "alice");
        assert_eq!(auth.info.email.as_deref(), Some("alice@example.com"));
        assert_eq!(auth.info.name.as_deref(), Some("Alice"));
        assert!(auth.assume_email_is_verified);
    }

    #[test]
    fn saml_configuration_generates_a_correlated_redirect_request() {
        let env = [
            ("SAML_ENABLED", "true"),
            ("SAML_ISSUER", "https://social.example"),
            ("SAML_IDP_SSO_TARGET_URL", "https://idp.example/sso"),
            ("SAML_ATTRIBUTES_STATEMENTS_EMAIL", "emailAddress"),
            ("SAML_IDP_SSO_TARGET_PARAMS", r#"{"hint":"login_hint"}"#),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        let config = SamlConfig::from_env(
            &env,
            "https://social.example/auth/auth/saml/callback",
            "https://social.example/",
        )
        .unwrap();
        assert_eq!(
            config.attributes.get("email"),
            Some(&vec!["emailAddress".to_owned()])
        );
        let mut session = crate::support::action_dispatch::session::Session::default();
        let params =
            crate::vendor::action_controller::Parameters::from_body("", b"", "hint=a+b%26c")
                .unwrap();
        let url = saml_authorization_url(&config, &mut session, &params).unwrap();
        assert!(url.starts_with("https://idp.example/sso?SAMLRequest="));
        assert!(url.ends_with("&login_hint=a+b%26c"));
        assert!(session.get_str("saml.request_id").is_some());
    }

    #[test]
    fn saml_target_params_must_map_names_to_strings() {
        let env = |value: &str| -> Env {
            [("SAML_IDP_SSO_TARGET_PARAMS".to_owned(), value.to_owned())]
                .into_iter()
                .collect()
        };
        assert_eq!(
            saml_target_params(&env(r#"{"a":"b"}"#)),
            Ok(vec![("a".to_owned(), "b".to_owned())])
        );
        for invalid in ["", "null", "[]", r#"{"a":1}"#, "hint=login_hint"] {
            assert!(saml_target_params(&env(invalid)).is_err(), "{invalid:?}");
        }
        assert_eq!(saml_target_params(&Env::new()), Ok(Vec::new()));
    }

    #[tokio::test]
    async fn the_token_request_goes_out_and_its_response_comes_back_whole() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buffer = [0; 4096];
            while !received.ends_with(b"code=abc") {
                let read = socket.read(&mut buffer).await.unwrap();
                assert!(read > 0, "the request ended early");
                received.extend_from_slice(&buffer[..read]);
            }
            socket
                .write_all(
                    b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nX-Probe: yes\r\n\
                      Content-Length: 2\r\nConnection: close\r\n\r\n{}",
                )
                .await
                .unwrap();
            String::from_utf8(received).unwrap()
        });
        let request = openidconnect::http::Request::builder()
            .method("POST")
            .uri(format!("http://{address}/token"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(b"code=abc".to_vec())
            .unwrap();

        let response = oidc_send(reqwest::Client::new(), request).await.unwrap();

        assert_eq!(response.status(), 201);
        assert_eq!(response.headers()["x-probe"], "yes");
        assert_eq!(response.body(), b"{}");
        let received = server.await.unwrap();
        assert!(
            received.starts_with("POST /token HTTP/1.1\r\n"),
            "{received}"
        );
        assert!(
            received.contains("content-type: application/x-www-form-urlencoded\r\n"),
            "{received}"
        );
        assert!(received.contains("content-length: 8\r\n"), "{received}");
    }

    /// A PKCS#8 RSA key and a self-signed certificate for it, both PEM.
    fn rsa_key_and_certificate(common_name: &str) -> (String, String) {
        use openssl::{asn1, bn, hash, pkey, rsa, x509};
        let key = pkey::PKey::from_rsa(rsa::Rsa::generate(2048).unwrap()).unwrap();
        let mut name = x509::X509NameBuilder::new().unwrap();
        name.append_entry_by_text("CN", common_name).unwrap();
        let name = name.build();
        let mut certificate = x509::X509::builder().unwrap();
        certificate.set_version(2).unwrap();
        let serial = bn::BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap();
        certificate.set_serial_number(&serial).unwrap();
        certificate.set_subject_name(&name).unwrap();
        certificate.set_issuer_name(&name).unwrap();
        certificate.set_pubkey(&key).unwrap();
        certificate
            .set_not_before(&asn1::Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        certificate
            .set_not_after(&asn1::Asn1Time::days_from_now(1).unwrap())
            .unwrap();
        certificate
            .sign(&key, hash::MessageDigest::sha256())
            .unwrap();
        (
            String::from_utf8(key.private_key_to_pem_pkcs8().unwrap()).unwrap(),
            String::from_utf8(certificate.build().to_pem().unwrap()).unwrap(),
        )
    }

    /// The `SAMLResponse` an identity provider posts back, signed with `key` and `algorithm`.
    fn signed_saml_response(
        config: &SamlConfig,
        key: &str,
        certificate: &str,
        algorithm: &str,
    ) -> String {
        use samlet::raw::metadata::{Endpoint, IdpMetadataConfig};
        use samlet::raw::{Binding, EntitySetting, IdentityProvider, LoginResponseOptions, User};
        let issuer = "https://idp.example/metadata";
        let (sp, _) = saml_entities(config, issuer, vec![certificate.to_owned()]).unwrap();
        let mut setting = EntitySetting::default();
        setting.private_key = Some(key.to_owned());
        setting.signing_cert = Some(certificate.to_owned());
        setting.request_signature_algorithm = algorithm.to_owned();
        let idp = IdentityProvider::from_config(
            &IdpMetadataConfig {
                entity_id: issuer.to_owned(),
                signing_certs: vec![certificate.to_owned()],
                single_sign_on_service: vec![Endpoint::new(Binding::Redirect, &config.idp_sso_url)],
                ..Default::default()
            },
            setting,
        )
        .unwrap();
        let options = LoginResponseOptions {
            in_response_to: Some("_request"),
            ..Default::default()
        };
        idp.create_login_response(
            &sp,
            Binding::Post,
            &User::new("alice@idp.example"),
            &options,
        )
        .unwrap()
        .context
    }

    #[test]
    fn a_saml_response_signed_with_the_idp_certificate_s_key_signs_in() {
        use samlet::constants::signature_algorithm::{RSA_SHA1, RSA_SHA256};
        let (key, certificate) = rsa_key_and_certificate("idp.example");
        let (other_key, other_certificate) = rsa_key_and_certificate("other.example");
        let config = SamlConfig {
            acs_url: "https://social.example/auth/auth/saml/callback".to_owned(),
            issuer: "https://social.example/auth/auth/saml/metadata".to_owned(),
            idp_sso_url: "https://idp.example/sso".to_owned(),
            idp_cert: Some(certificate.clone()),
            idp_fingerprint: None,
            name_id_format: None,
            certificate: None,
            private_key: None,
            want_assertions_signed: false,
            want_assertions_encrypted: false,
            assume_email_is_verified: false,
            uid_attribute: None,
            allowed_clock_drift: 0,
            attributes: std::collections::HashMap::new(),
            runtime_params: Vec::new(),
        };
        let sign_in = |response: &str| {
            let mut session = crate::support::action_dispatch::session::Session::default();
            session.set(
                "saml.request_id",
                serde_json::Value::String("_request".to_owned()),
            );
            saml_auth(&config, response, &mut session)
        };

        // RSA-SHA1 is what crypto-legacy-algorithms keeps; ruby-saml accepts it too.
        for algorithm in [RSA_SHA256, RSA_SHA1] {
            let response = signed_saml_response(&config, &key, &certificate, algorithm);
            let xml = String::from_utf8(openssl::base64::decode_block(&response).unwrap()).unwrap();
            assert!(xml.contains(&format!("Algorithm=\"{algorithm}\"")), "{xml}");
            let auth = sign_in(&response).unwrap_or_else(|error| panic!("{algorithm}: {error}"));
            assert_eq!(
                (auth.provider.as_str(), auth.uid.as_str()),
                ("saml", "alice@idp.example")
            );
        }

        let forged = signed_saml_response(&config, &other_key, &other_certificate, RSA_SHA256);
        assert!(sign_in(&forged).is_err());
    }
}
