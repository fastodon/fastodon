use crate::config::routes::Routes;
use crate::vendor::ruby_string::is_blank;
use crate::vendor::ruby_uri;
use crate::vendor::vite_ruby;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Uri(ruby_uri::Error),
    AssetPipeline(String),
    Attachment(crate::support::paperclip::attachment::Error),
    Vite(vite_ruby::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetConfig {
    pub asset_host: Option<String>,
    pub relative_url_root: Option<String>,
    pub use_s3: bool,
    pub use_swift: bool,
}

impl AssetConfig {
    pub fn use_storage(&self) -> bool {
        self.use_s3 || self.use_swift
    }

    pub fn asset_host(&self, routes: &Routes) -> String {
        self.asset_host.clone().unwrap_or_else(|| routes.root_url())
    }
}

pub fn asset_url(source: &str, config: &AssetConfig) -> Result<String, Error> {
    if is_blank(source) {
        return Ok(String::new());
    }
    if is_uri(source) {
        return Ok(source.to_owned());
    }

    let (head, tail) = split_tail(source);

    if !head.starts_with('/') {
        return Err(Error::AssetPipeline(source.to_owned()));
    }

    let mut out = head.to_owned();
    if let Some(root) = &config.relative_url_root {
        if !out.starts_with(&format!("{root}/")) {
            out = join_path(root, &out);
        }
    }
    if let Some(host) = &config.asset_host {
        out = join_path(host, &out);
    }
    out.push_str(tail);
    Ok(out)
}

fn is_uri(source: &str) -> bool {
    if source.starts_with("//") {
        return true;
    }
    let lower = source.to_ascii_lowercase();
    if lower.starts_with("cid:") || lower.starts_with("data:") {
        return true;
    }
    match lower.find("://") {
        Some(index) if index > 0 => lower[..index]
            .bytes()
            .all(|byte| byte == b'-' || byte.is_ascii_lowercase()),
        _ => false,
    }
}

fn split_tail(source: &str) -> (&str, &str) {
    for (index, c) in source.char_indices() {
        if c != '?' && c != '#' {
            continue;
        }
        let rest = &source[index + c.len_utf8()..];
        let line = rest.split('\n').next().unwrap_or_default();
        if !line.is_empty() {
            return (&source[..index], &source[index..]);
        }
    }
    (source, "")
}

fn join_path(left: &str, right: &str) -> String {
    format!(
        "{}/{}",
        left.trim_end_matches('/'),
        right.trim_start_matches('/')
    )
}

pub fn full_asset_url(
    source: &str,
    config: &AssetConfig,
    routes: &Routes,
) -> Result<String, Error> {
    let source = if config.use_storage() {
        source.to_owned()
    } else {
        asset_url(source, config)?
    };
    ruby_uri::join(&config.asset_host(routes), &source).map_err(Error::Uri)
}

pub fn frontend_asset_path(
    source: &str,
    entry_type: Option<vite_ruby::EntryType>,
    vite: &vite_ruby::Config,
    manifest: &vite_ruby::Manifest,
    config: &AssetConfig,
) -> Result<String, Error> {
    let path = manifest
        .path_for(vite, source, entry_type)
        .map_err(Error::Vite)?;
    asset_url(&path, config)
}

pub fn frontend_asset_url(
    source: &str,
    entry_type: Option<vite_ruby::EntryType>,
    vite: &vite_ruby::Config,
    manifest: &vite_ruby::Manifest,
    config: &AssetConfig,
    routes: &Routes,
) -> Result<String, Error> {
    let path = frontend_asset_path(source, entry_type, vite, manifest, config)?;
    ruby_uri::join(&config.asset_host(routes), &path).map_err(Error::Uri)
}

pub struct MediaConfig<'a> {
    pub options: &'a crate::support::paperclip::attachment::Options,
    pub backend: &'a crate::support::paperclip::storage::Backend,
    pub swift_temp_url_key: Option<&'a str>,
    pub assets: &'a AssetConfig,
    pub routes: &'a Routes,
}

pub fn expiring_asset_url(
    attachment: &crate::support::paperclip::attachment::Attachment,
    style: Option<&str>,
    expires_in: i64,
    media: &MediaConfig<'_>,
) -> Result<String, Error> {
    let MediaConfig {
        options,
        backend,
        swift_temp_url_key,
        assets: config,
        routes,
    } = media;
    let swift_temp_url_key = *swift_temp_url_key;
    use crate::support::paperclip::attachment::Storage;
    use crate::support::paperclip::storage::Expires;

    let plain_url = || {
        let url = attachment
            .url(
                options,
                style,
                crate::support::paperclip::attachment::UrlOverrides::NONE,
            )
            .map_err(Error::Attachment)?;
        full_asset_url(&url, config, routes)
    };

    match options.storage {
        Storage::S3 | Storage::Azure => attachment
            .expiring_url(options, backend, style, Expires::In(expires_in))
            .map_err(Error::Attachment),
        Storage::Fog => {
            if swift_temp_url_key.is_some_and(|key| !is_blank(key)) {
                attachment
                    .expiring_url(
                        options,
                        backend,
                        style,
                        Expires::At(crate::support::paperclip::storage::now_seconds() + expires_in),
                    )
                    .map_err(Error::Attachment)
            } else {
                plain_url()
            }
        }
        Storage::Filesystem => plain_url(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routes() -> Routes {
        Routes::new("cb6e6126.ngrok.io", true)
    }

    fn config(asset_host: Option<&str>, use_storage: bool) -> AssetConfig {
        AssetConfig {
            asset_host: asset_host.map(str::to_owned),
            relative_url_root: None,
            use_s3: use_storage,
            use_swift: false,
        }
    }

    #[test]
    fn a_root_relative_source_gets_the_root_url() {
        assert_eq!(
            full_asset_url("/system/a.png", &config(None, false), &routes()).unwrap(),
            "https://cb6e6126.ngrok.io/system/a.png"
        );
    }

    #[test]
    fn an_absolute_source_passes_through_whatever_the_host_is() {
        for use_storage in [false, true] {
            assert_eq!(
                full_asset_url(
                    "https://files.example/x.png",
                    &config(Some("https://cdn.example"), use_storage),
                    &routes()
                )
                .unwrap(),
                "https://files.example/x.png"
            );
        }
    }

    #[test]
    fn a_protocol_relative_source_borrows_the_hosts_scheme() {
        assert_eq!(
            full_asset_url("//files.example/x.png", &config(None, false), &routes()).unwrap(),
            "https://files.example/x.png"
        );
    }

    #[test]
    fn a_prefixed_asset_host_is_only_kept_when_asset_url_runs() {
        assert_eq!(
            full_asset_url(
                "/a.png",
                &config(Some("https://cdn.example/prefix"), false),
                &routes()
            )
            .unwrap(),
            "https://cdn.example/prefix/a.png"
        );
        assert_eq!(
            full_asset_url(
                "/a.png",
                &config(Some("https://cdn.example/prefix"), true),
                &routes()
            )
            .unwrap(),
            "https://cdn.example/a.png"
        );
    }

    #[test]
    fn a_protocol_relative_asset_host_cannot_be_joined() {
        assert_eq!(
            full_asset_url("/a.png", &config(Some("//cdn.example"), false), &routes()),
            Err(Error::Uri(ruby_uri::Error::BothRelative))
        );
    }

    #[test]
    fn a_pipeline_source_is_reported_rather_than_guessed() {
        assert_eq!(
            full_asset_url("relative/x.png", &config(None, false), &routes()),
            Err(Error::AssetPipeline("relative/x.png".into()))
        );
        assert_eq!(
            full_asset_url("relative/x.png", &config(None, true), &routes()).unwrap(),
            "https://cb6e6126.ngrok.io/relative/x.png"
        );
    }

    #[test]
    fn a_blank_source_collapses_to_the_host() {
        assert_eq!(
            full_asset_url("", &config(None, false), &routes()).unwrap(),
            "https://cb6e6126.ngrok.io/"
        );
        assert_eq!(
            full_asset_url("", &config(Some("https://cdn.example"), false), &routes()).unwrap(),
            "https://cdn.example"
        );
    }
}
