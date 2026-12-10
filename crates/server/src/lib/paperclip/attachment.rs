use indexmap::IndexMap;

use super::attachment_kinds::ATTACHMENT_KINDS;
use super::interpolations;
use super::url_generator;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("paperclip interpolation recursed indefinitely")]
    InfiniteInterpolation,
    #[error("unknown paperclip interpolation: {0}")]
    UnknownInterpolation(String),
    #[error("the attachment content type has no supported extension")]
    ContentTypeExtensionUnsupported,
    #[error("PAPERCLIP_SECRET is required")]
    HashSecretMissing,
    #[error("unknown attachment kind: {0}.{1}")]
    UnknownAttachmentKind(String, String),
    #[error("the attachment has no original filename")]
    NoOriginalFilename,
    #[error("the {0} storage client is required")]
    RequiresStorageClient(&'static str),
    #[error(transparent)]
    Storage(super::storage::Error),
    #[error("the S3 bucket is missing")]
    MissingBucket,
    #[error("the storage container is missing")]
    MissingContainer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Id {
    Integer(i64),
    Text(String),
    Nil,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    pub format: Option<String>,
    pub content_type: Option<String>,
    pub geometry: Option<String>,
    pub pixels: Option<u64>,
    pub static_image: bool,
    pub blurhash: bool,
    pub time: Option<i64>,
    pub convert_options: super::transcoder::ConvertOptions,
    pub passthrough: Option<super::transcoder::Passthrough>,
    pub vfr_frame_rate_threshold: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub class_name: String,
    pub name: String,
    pub id: Id,
    pub to_param: Option<String>,
    pub local: Option<bool>,
    pub storage_schema_version: i32,
    pub original_filename: Option<String>,
    pub content_type: Option<String>,
    pub updated_at: Option<i64>,
    pub fingerprint: Option<String>,
    pub styles: IndexMap<String, Style>,
    pub default_style: String,
}

impl Attachment {
    pub fn class_token(&self) -> Result<&'static str, Error> {
        self.kind().map(|kind| kind.2)
    }

    pub fn attachment_token(&self) -> Result<&'static str, Error> {
        self.kind().map(|kind| kind.3)
    }

    fn kind(
        &self,
    ) -> Result<&'static (&'static str, &'static str, &'static str, &'static str), Error> {
        ATTACHMENT_KINDS
            .iter()
            .find(|(class_name, name, _, _)| *class_name == self.class_name && *name == self.name)
            .ok_or_else(|| Error::UnknownAttachmentKind(self.class_name.clone(), self.name.clone()))
    }

    pub fn style(&self, style_name: &str) -> Option<&Style> {
        self.styles.get(style_name)
    }

    pub fn url(
        &self,
        options: &Options,
        style_name: Option<&str>,
        overrides: UrlOverrides,
    ) -> Result<String, Error> {
        let style = style_name.unwrap_or(&self.default_style);
        url_generator::url_for(self, options, style, overrides)
    }

    pub fn default_url(
        &self,
        options: &Options,
        style_name: Option<&str>,
    ) -> Result<String, Error> {
        let style = style_name.unwrap_or(&self.default_style);
        interpolations::interpolate(&options.default_url, self, options, style)
    }

    pub fn path(
        &self,
        options: &Options,
        style_name: Option<&str>,
    ) -> Result<Option<String>, Error> {
        if self.original_filename.is_none() {
            return Ok(None);
        }
        let style = style_name.unwrap_or(&self.default_style);
        Ok(Some(interpolations::interpolate(
            &options.path,
            self,
            options,
            style,
        )?))
    }

    pub fn expiring_url(
        &self,
        options: &Options,
        backend: &super::storage::Backend,
        style_name: Option<&str>,
        expires: super::storage::Expires,
    ) -> Result<String, Error> {
        let style = style_name.unwrap_or(&self.default_style);
        let Some(path) = self.path(options, Some(style))? else {
            return self.url(options, Some(style), UrlOverrides::NONE);
        };
        backend
            .expiring_url(path.trim_start_matches('/'), expires)
            .map_err(Error::Storage)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct UrlOverrides {
    pub timestamp: Option<bool>,
    pub escape: Option<bool>,
}

impl UrlOverrides {
    pub const NONE: Self = Self {
        timestamp: None,
        escape: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    Filesystem,
    S3,
    Fog,
    Azure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub storage: Storage,
    pub path: String,
    pub url: String,
    pub default_url: String,
    pub use_timestamp: bool,
    pub escape_url: bool,
    pub rails_root: String,
    pub rails_env: String,

    pub s3_protocol: String,
    pub s3_host_name: String,
    pub s3_host_alias: Option<String>,
    pub s3_bucket: Option<String>,
    pub s3_prefixes_in_alias: usize,

    pub fog_host: Option<String>,
    pub fog_storage_url: Option<String>,

    pub azure_protocol: String,
    pub azure_host_alias: Option<String>,
    pub azure_prefixes_in_alias: usize,
    pub azure_account_name: Option<String>,
    pub azure_container: Option<String>,
    pub azure_host_suffix: String,
}

impl Options {
    pub fn s3_protocol_with_colon(&self) -> String {
        if self.s3_protocol.is_empty() {
            String::new()
        } else {
            format!("{}:", self.s3_protocol)
        }
    }

    pub fn azure_protocol_with_colon(&self) -> String {
        if self.azure_protocol.is_empty() {
            String::new()
        } else {
            format!("{}:", self.azure_protocol)
        }
    }
}
