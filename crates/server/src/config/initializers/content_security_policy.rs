use crate::app::lib::content_security_policy::{Config, SsoHost};
use crate::config::env::{self, RailsEnv};

pub const HEADER: &str = "content-security-policy";

pub const NONCE_DIRECTIVES: [&str; 1] = ["style-src"];

pub const SELF: &str = "'self'";
pub const NONE: &str = "'none'";
pub const DATA: &str = "data:";
pub const BLOB: &str = "blob:";
pub const HTTPS: &str = "https:";
pub const HTTP: &str = "http:";
pub const UNSAFE_INLINE: &str = "'unsafe-inline'";
pub const UNSAFE_EVAL: &str = "'unsafe-eval'";
pub const WASM_UNSAFE_EVAL: &str = "'wasm-unsafe-eval'";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sources {
    List(Vec<String>),
    Flag,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    directives: Vec<(String, Sources)>,
}

impl Policy {
    pub fn set(&mut self, name: &str, sources: &[&str]) {
        let sources = Sources::List(sources.iter().map(|source| (*source).to_owned()).collect());
        match self
            .directives
            .iter_mut()
            .find(|(directive, _)| directive == name)
        {
            Some((_, existing)) => *existing = sources,
            None => self.directives.push((name.to_owned(), sources)),
        }
    }

    pub fn flag(&mut self, name: &str) {
        match self
            .directives
            .iter_mut()
            .find(|(directive, _)| directive == name)
        {
            Some((_, existing)) => *existing = Sources::Flag,
            None => self.directives.push((name.to_owned(), Sources::Flag)),
        }
    }

    pub fn delete(&mut self, name: &str) {
        self.directives.retain(|(directive, _)| directive != name);
    }

    pub fn get(&self, name: &str) -> Option<&Vec<String>> {
        self.directives
            .iter()
            .find(|(directive, _)| directive == name)
            .and_then(|(_, sources)| match sources {
                Sources::List(sources) => Some(sources),
                Sources::Flag => None,
            })
    }

    pub fn take(&mut self, name: &str) -> Option<Vec<String>> {
        let index = self
            .directives
            .iter()
            .position(|(directive, _)| directive == name)?;
        match self.directives.remove(index).1 {
            Sources::List(sources) => Some(sources),
            Sources::Flag => None,
        }
    }

    pub fn build(&self, nonce: Option<&str>, nonce_directives: &[&str]) -> String {
        self.directives
            .iter()
            .map(|(directive, sources)| match sources {
                Sources::List(sources) => {
                    let joined = sources.join(" ");
                    match nonce.filter(|_| nonce_directives.contains(&directive.as_str())) {
                        Some(nonce) => format!("{directive} {joined} 'nonce-{nonce}'"),
                        None => format!("{directive} {joined}"),
                    }
                }
                Sources::Flag => directive.clone(),
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

pub fn nonce() -> String {
    crate::vendor::secure_random::base64(16)
}

pub fn global(
    config: &Config<'_>,
    discovered_sso_host: Option<&str>,
    streaming_api_base_url: &str,
) -> Policy {
    let assets_host = config.assets_host().unwrap_or_default();
    let media_hosts = config.media_hosts();
    let sso_host = sso_host_value(config, discovered_sso_host);

    let mut policy = Policy::default();
    policy.set("base-uri", &[NONE]);
    policy.set("default-src", &[NONE]);
    policy.set("frame-ancestors", &[NONE]);
    policy.set("font-src", &[SELF, &assets_host]);

    let media: Vec<&str> = media_hosts.iter().map(String::as_str).collect();

    let mut img = vec![SELF, DATA, BLOB];
    img.extend(media.iter().copied());
    policy.set("img-src", &img);

    let mut media_src = vec![SELF, DATA];
    media_src.extend(media.iter().copied());
    policy.set("media-src", &media_src);

    policy.set("manifest-src", &[SELF, &assets_host]);

    match sso_host.as_deref() {
        Some(sso_host) => policy.set("form-action", &[SELF, sso_host]),
        None => policy.set("form-action", &[SELF]),
    }

    policy.set("child-src", &[SELF, BLOB, &assets_host]);
    policy.set("worker-src", &[SELF, BLOB, &assets_host]);

    let mut connect = vec![SELF, DATA, BLOB];
    connect.extend(media.iter().copied());
    connect.push(streaming_api_base_url);
    policy.set("connect-src", &connect);

    policy.set("script-src", &[SELF, &assets_host, WASM_UNSAFE_EVAL]);
    policy.set("frame-src", &[SELF, HTTPS]);
    policy.set("style-src", &[SELF, &assets_host]);

    policy
}

pub fn sso_host_value(config: &Config<'_>, discovered: Option<&str>) -> Option<String> {
    match config.sso_host() {
        SsoHost::None => None,
        SsoHost::Url(url) => Some(url),
        SsoHost::Discover { .. } => discovered.map(str::to_owned),
    }
}

pub async fn discover_sso_host(config: &Config<'_>) -> Option<String> {
    let SsoHost::Discover {
        issuer: Some(issuer),
    } = config.sso_host()
    else {
        return None;
    };
    crate::app::lib::request::detached(move || discover_authorization_endpoint(&issuer)).await
}

pub const DISCOVERY_PATH: &str = "/.well-known/openid-configuration";

fn discover_authorization_endpoint(issuer: &str) -> Option<String> {
    let process = env::process();
    let environment =
        crate::app::lib::request::Environment::resolve(process, RailsEnv::from_env(process))
            .ok()?;
    let url = format!("{}{DISCOVERY_PATH}", issuer.trim_end_matches('/'));
    let date = chrono::Utc::now().to_rfc2822();
    let mut request =
        crate::app::lib::request::PreparedRequest::new("get", &url, &date, None, &environment)
            .ok()?;
    request.add_headers("Accept", "application/json");
    let mut response = request.perform(None).ok()?;
    if response.code != 200 {
        return None;
    }
    let body = response
        .body_with_limit(crate::app::lib::request::DEFAULT_BODY_LIMIT)
        .ok()?;
    let document: serde_json::Value = serde_json::from_slice(&body).ok()?;
    document
        .get("authorization_endpoint")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}
