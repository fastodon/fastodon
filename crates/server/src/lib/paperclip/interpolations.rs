use super::attachment::{Attachment, Error, Id, Options, Storage, UrlOverrides};
use super::url_generator;
use crate::vendor::ruby_file::basename;
use crate::vendor::ruby_string::is_blank;

const BASE_INTERPOLATIONS: [&str; 20] = [
    "attachment",
    "basename",
    "class",
    "content_type_extension",
    "dotextension",
    "extension",
    "filename",
    "fingerprint",
    "hash",
    "id",
    "id_partition",
    "param",
    "prefix_path",
    "prefix_url",
    "rails_env",
    "rails_root",
    "style",
    "timestamp",
    "updated_at",
    "url",
];

fn storage_interpolations(storage: Storage) -> &'static [&'static str] {
    match storage {
        Storage::Filesystem => &[],
        Storage::S3 => &["asset_host", "s3_alias_url", "s3_domain_url", "s3_path_url"],
        Storage::Fog => &["fog_public_url"],
        Storage::Azure => &["azure_alias_url", "azure_path_url"],
    }
}

pub fn interpolators(storage: Storage) -> Vec<(&'static str, String)> {
    let mut names: Vec<&'static str> = BASE_INTERPOLATIONS.to_vec();
    names.extend_from_slice(storage_interpolations(storage));
    names.sort_unstable();
    names.reverse();
    names
        .into_iter()
        .map(|name| (name, format!(":{name}")))
        .collect()
}

pub fn interpolate(
    pattern: &str,
    attachment: &Attachment,
    options: &Options,
    style: &str,
) -> Result<String, Error> {
    interpolate_inner(pattern, attachment, options, style, false)
}

pub(super) fn interpolate_guarded(
    pattern: &str,
    attachment: &Attachment,
    options: &Options,
    style: &str,
) -> Result<String, Error> {
    interpolate_inner(pattern, attachment, options, style, true)
}

fn interpolate_inner(
    pattern: &str,
    attachment: &Attachment,
    options: &Options,
    style: &str,
    in_url: bool,
) -> Result<String, Error> {
    let mut result = pattern.to_owned();
    for (name, token) in interpolators(options.storage) {
        if !result.contains(&token) {
            continue;
        }
        let value = value_for(name, attachment, options, style, in_url)?;
        result = result.replace(&token, &value);
    }
    Ok(result)
}

fn value_for(
    name: &str,
    attachment: &Attachment,
    options: &Options,
    style: &str,
    in_url: bool,
) -> Result<String, Error> {
    match name {
        "attachment" => Ok(attachment.attachment_token()?.to_owned()),
        "basename" => Ok(basename_without_extension(original_filename(attachment)?)),
        "class" => Ok(attachment.class_token()?.to_owned()),
        "content_type_extension" => content_type_extension(attachment, style),
        "dotextension" => {
            let extension = extension(attachment, style)?;
            Ok(if extension.is_empty() {
                extension
            } else {
                format!(".{extension}")
            })
        }
        "extension" => extension(attachment, style),
        "filename" => filename(attachment, style),
        "fingerprint" => Ok(attachment.fingerprint.clone().unwrap_or_default()),
        "hash" => Err(Error::HashSecretMissing),
        "id" => Ok(match &attachment.id {
            Id::Integer(id) => id.to_string(),
            Id::Text(id) => id.clone(),
            Id::Nil => String::new(),
        }),
        "id_partition" => Ok(id_partition(&attachment.id)),
        "param" => Ok(attachment.to_param.clone().unwrap_or_default()),
        "prefix_path" => Ok(prefix(attachment, std::path::MAIN_SEPARATOR_STR)),
        "prefix_url" => Ok(prefix(attachment, "/")),
        "rails_env" => Ok(options.rails_env.clone()),
        "rails_root" => Ok(options.rails_root.clone()),
        "style" => Ok(style.to_owned()),
        "timestamp" => timestamp(attachment),
        "updated_at" => Ok(attachment
            .updated_at
            .map(|value| value.to_string())
            .unwrap_or_default()),
        "url" => {
            if in_url {
                return Err(Error::InfiniteInterpolation);
            }
            url_generator::url_for_inner(
                attachment,
                options,
                style,
                UrlOverrides {
                    timestamp: Some(false),
                    escape: Some(false),
                },
                true,
            )
        }
        "asset_host" => Ok(strip_leading_slash(&require_path(
            attachment, options, style,
        )?)),
        "s3_alias_url" => s3_alias_url(attachment, options, style),
        "s3_domain_url" => s3_domain_url(attachment, options, style),
        "s3_path_url" => s3_path_url(attachment, options, style),
        "fog_public_url" => fog_public_url(attachment, options, style),
        "azure_alias_url" => azure_alias_url(attachment, options, style),
        "azure_path_url" => azure_path_url(attachment, options, style),
        other => Err(Error::UnknownInterpolation(other.to_owned())),
    }
}

fn original_filename(attachment: &Attachment) -> Result<&str, Error> {
    attachment
        .original_filename
        .as_deref()
        .ok_or(Error::NoOriginalFilename)
}

fn filename(attachment: &Attachment, style: &str) -> Result<String, Error> {
    if style == "original" {
        return Ok(attachment.original_filename.clone().unwrap_or_default());
    }
    let base = basename_without_extension(original_filename(attachment)?);
    let extension = extension(attachment, style)?;
    let parts: Vec<String> = [base, extension]
        .into_iter()
        .filter(|part| !is_blank(part))
        .collect();
    Ok(parts.join("."))
}

fn content_type_extension(attachment: &Attachment, style: &str) -> Result<String, Error> {
    if let Some(format) = attachment
        .style(style)
        .and_then(|style| style.format.clone())
    {
        return Ok(format);
    }
    let content_type = attachment.content_type.as_deref().unwrap_or_default();
    let candidates = crate::vendor::mime_types::extensions_for(content_type);
    let original = extension(attachment, style)?;

    if candidates.contains(&original.as_str()) {
        return Ok(original);
    }
    if let Some(first) = candidates.first() {
        return Ok((*first).to_owned());
    }
    match content_type.rsplit_once('/') {
        Some((_, subtype)) => Ok(subtype.to_owned()),
        None => Err(Error::ContentTypeExtensionUnsupported),
    }
}

fn extension(attachment: &Attachment, style: &str) -> Result<String, Error> {
    if let Some(format) = attachment
        .style(style)
        .and_then(|style| style.format.clone())
    {
        return Ok(format);
    }
    let name = original_filename(attachment)?;
    Ok(extname(basename(name)).trim_start_matches('.').to_owned())
}

fn extname(base: &str) -> String {
    let Some(index) = base.rfind('.') else {
        return String::new();
    };
    let stem = &base[..index];
    if stem.is_empty() || stem.chars().all(|c| c == '.') {
        return String::new();
    }
    base[index..].to_owned()
}

fn basename_without_extension(path: &str) -> String {
    let base = basename(path);
    let extension = extname(base);
    base[..base.len() - extension.len()].to_owned()
}

fn id_partition(id: &Id) -> String {
    match id {
        Id::Integer(id) => {
            let padded = if *id < 1_000_000_000 {
                format!("{id:09}")
            } else {
                format!("{id:012}")
            };
            chunks_of_three(&padded).join("/")
        }
        Id::Text(id) => {
            let chars: Vec<char> = id.chars().collect();
            chars
                .chunks(3)
                .filter(|chunk| chunk.len() == 3)
                .take(3)
                .map(|chunk| chunk.iter().collect::<String>())
                .collect::<Vec<_>>()
                .join("/")
        }
        Id::Nil => String::new(),
    }
}

fn chunks_of_three(value: &str) -> Vec<String> {
    let digits: Vec<char> = value.chars().filter(char::is_ascii_digit).collect();
    digits
        .chunks(3)
        .filter(|chunk| chunk.len() == 3)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

fn prefix(attachment: &Attachment, separator: &str) -> String {
    if attachment.storage_schema_version >= 1 && attachment.local == Some(false) {
        format!("cache{separator}")
    } else {
        String::new()
    }
}

fn timestamp(attachment: &Attachment) -> Result<String, Error> {
    let epoch = attachment.updated_at.ok_or(Error::NoOriginalFilename)?;
    let stamp = chrono::DateTime::from_timestamp(epoch, 0).ok_or(Error::NoOriginalFilename)?;
    Ok(stamp.format("%Y-%m-%d %H:%M:%S UTC").to_string())
}

fn require_path(attachment: &Attachment, options: &Options, style: &str) -> Result<String, Error> {
    interpolate(&options.path, attachment, options, style)
}

fn strip_leading_slash(path: &str) -> String {
    path.strip_prefix('/').unwrap_or(path).to_owned()
}

fn s3_path_url(attachment: &Attachment, options: &Options, style: &str) -> Result<String, Error> {
    let bucket = options.s3_bucket.as_deref().ok_or(Error::MissingBucket)?;
    let path = require_path(attachment, options, style)?;
    Ok(format!(
        "{}//{}/{}/{}",
        options.s3_protocol_with_colon(),
        options.s3_host_name,
        bucket,
        strip_leading_slash(&path)
    ))
}

fn s3_domain_url(attachment: &Attachment, options: &Options, style: &str) -> Result<String, Error> {
    let bucket = options.s3_bucket.as_deref().ok_or(Error::MissingBucket)?;
    let path = require_path(attachment, options, style)?;
    Ok(format!(
        "{}//{}.{}/{}",
        options.s3_protocol_with_colon(),
        bucket,
        options.s3_host_name,
        strip_leading_slash(&path)
    ))
}

fn s3_alias_url(attachment: &Attachment, options: &Options, style: &str) -> Result<String, Error> {
    let path = require_path(attachment, options, style)?;
    Ok(format!(
        "{}//{}/{}",
        options.s3_protocol_with_colon(),
        options.s3_host_alias.as_deref().unwrap_or_default(),
        drop_prefix_segments(&path, options.s3_prefixes_in_alias)
    ))
}

fn azure_alias_url(
    attachment: &Attachment,
    options: &Options,
    style: &str,
) -> Result<String, Error> {
    let path = require_path(attachment, options, style)?;
    Ok(format!(
        "{}//{}/{}",
        options.azure_protocol_with_colon(),
        options.azure_host_alias.as_deref().unwrap_or_default(),
        drop_prefix_segments(&path, options.azure_prefixes_in_alias)
    ))
}

fn drop_prefix_segments(path: &str, skip: usize) -> String {
    let segments = ruby_split_slash(path);
    let kept = segments.get(skip..).unwrap_or(&[]).join("/");
    strip_leading_slash(&kept)
}

fn ruby_split_slash(value: &str) -> Vec<&str> {
    if value.is_empty() {
        return Vec::new();
    }
    let mut segments: Vec<&str> = value.split('/').collect();
    while segments.last().is_some_and(|last| last.is_empty()) {
        segments.pop();
    }
    segments
}

fn azure_path_url(
    attachment: &Attachment,
    options: &Options,
    style: &str,
) -> Result<String, Error> {
    let container = options
        .azure_container
        .as_deref()
        .ok_or(Error::MissingContainer)?;
    let path = require_path(attachment, options, style)?;
    let key = format!("{container}/{}", strip_leading_slash(&path));
    let host = format!(
        "https://{}.blob.{}",
        options.azure_account_name.as_deref().unwrap_or_default(),
        options.azure_host_suffix
    );
    Ok(join_path(&host, &cgi_escape_azure(&key)))
}

fn cgi_escape_azure(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push_str("%20"),
            b'/' | b'\\' => out.push('/'),
            other => crate::vendor::hex::push_percent_upper(&mut out, other),
        }
    }
    out
}

fn join_path(host: &str, path: &str) -> String {
    format!(
        "{}/{}",
        host.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

fn fog_public_url(
    attachment: &Attachment,
    options: &Options,
    style: &str,
) -> Result<String, Error> {
    use crate::support::paperclip::storage::swift;

    let path = require_path(attachment, options, style)?;
    match options.fog_host.as_deref() {
        Some(fog_host) => Ok(format!(
            "{}/{path}",
            swift::dynamic_fog_host(fog_host, &path)
        )),
        None => match options.fog_storage_url.as_deref() {
            Some(storage_url) => Ok(format!(
                "{}/{}",
                storage_url.trim_end_matches('/'),
                swift::escape(&path, "/")
            )),
            None => Err(Error::RequiresStorageClient(
                "fog public_url without fog_host asks the live OpenStack connection",
            )),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_order_is_descending_so_id_partition_beats_id() {
        let tokens: Vec<String> = interpolators(Storage::Filesystem)
            .into_iter()
            .map(|(_, token)| token)
            .collect();
        let partition = tokens.iter().position(|t| t == ":id_partition").unwrap();
        let id = tokens.iter().position(|t| t == ":id").unwrap();
        assert!(partition < id);
        assert_eq!(tokens.first().map(String::as_str), Some(":url"));
        assert_eq!(tokens.last().map(String::as_str), Some(":attachment"));
    }

    #[test]
    fn file_extname_matches_ruby() {
        assert_eq!(extname("a.png"), ".png");
        assert_eq!(extname("a.b.c.gif"), ".gif");
        assert_eq!(extname("...png"), "");
        assert_eq!(extname(".png"), "");
        assert_eq!(extname("a."), ".");
        assert_eq!(extname(".."), "");
        assert_eq!(extname("a..b"), ".b");
        assert_eq!(extname("a"), "");
    }

    #[test]
    fn basename_strips_directories_and_one_extension() {
        assert_eq!(basename_without_extension("x/y.png"), "y");
        assert_eq!(basename_without_extension("a.b.c.gif"), "a.b.c");
        assert_eq!(basename_without_extension("...png"), "...png");
        assert_eq!(basename_without_extension("a."), "a");
        assert_eq!(basename_without_extension(""), "");
    }

    #[test]
    fn id_partition_widens_at_a_billion() {
        assert_eq!(id_partition(&Id::Integer(0)), "000/000/000");
        assert_eq!(id_partition(&Id::Integer(1234)), "000/001/234");
        assert_eq!(id_partition(&Id::Integer(999_999_999)), "999/999/999");
        assert_eq!(id_partition(&Id::Integer(1_000_000_000)), "001/000/000/000");
        assert_eq!(
            id_partition(&Id::Integer(114_514_191_981_000_000)),
            "114/514/191/981/000/000"
        );
        assert_eq!(id_partition(&Id::Nil), "");
        assert_eq!(
            id_partition(&Id::Text("abcdefghijkl".into())),
            "abc/def/ghi"
        );
        assert_eq!(id_partition(&Id::Text("ab".into())), "");
    }
}
