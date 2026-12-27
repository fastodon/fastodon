use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::support::paperclip::attachment::{Attachment, Storage as StorageBackend, UrlOverrides};

pub const DEFAULT_STYLES: [&str; 1] = ["original"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Public,
    Private,
}

pub fn applies(storage: StorageBackend, s3_permission: Option<&str>) -> bool {
    match storage {
        StorageBackend::S3 => s3_permission != Some(""),
        StorageBackend::Filesystem => true,
        _ => false,
    }
}

pub fn s3_acl(direction: Direction, s3_permissions: &str) -> String {
    match direction {
        Direction::Public => s3_permissions.to_owned(),
        Direction::Private => "private".to_owned(),
    }
}

pub fn filesystem_mask(direction: Direction, umask: u32) -> u32 {
    let base = match direction {
        Direction::Public => 0o666,
        Direction::Private => 0o600,
    };
    base & !umask
}

pub async fn call(
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    attachments: &[MediaAttachmentRow],
    direction: Direction,
    s3_permissions: &str,
) -> AppResult<()> {
    let cache_buster_enabled =
        crate::config::cache_buster::CacheBusterConfig::enabled_from_process();
    if !applies(storage.options.storage, Some(s3_permissions)) {
        return Ok(());
    }

    for attachment in attachments {
        for named in [
            attachment.file_attachment(),
            attachment.thumbnail_attachment(),
        ] {
            if named.original_filename.as_deref().is_none_or(is_blank) {
                continue;
            }
            for style in styles_for(&named) {
                apply(storage, &named, &style, direction, s3_permissions).await;
                if cache_buster_enabled {
                    if let Ok(url) = named.url(storage.options, Some(&style), UrlOverrides::NONE) {
                        workers::perform_async(
                            redis,
                            workers::cache_buster(),
                            vec![serde_json::Value::String(url)],
                        )
                        .await?;
                    }
                }
            }
        }
    }

    Ok(())
}

fn styles_for(attachment: &Attachment) -> Vec<String> {
    let mut styles: Vec<String> = DEFAULT_STYLES
        .iter()
        .map(|style| (*style).to_owned())
        .collect();
    for name in attachment.styles.keys() {
        if !styles.contains(name) {
            styles.push(name.clone());
        }
    }
    styles
}

async fn apply(
    storage: &Storage<'_>,
    attachment: &Attachment,
    style: &str,
    direction: Direction,
    s3_permissions: &str,
) {
    let Ok(Some(key)) = attachment.path(storage.options, Some(style)) else {
        return;
    };

    match storage.options.storage {
        StorageBackend::S3 => {
            let acl = s3_acl(direction, s3_permissions);
            let _ = storage.store.put_acl(&key, &acl).await;
        }
        #[cfg(unix)]
        StorageBackend::Filesystem => {
            let mask = filesystem_mask(direction, current_umask());
            let _ = tokio::fs::set_permissions(
                &key,
                std::os::unix::fs::PermissionsExt::from_mode(mask),
            )
            .await;
        }
        _ => {}
    }
}

#[cfg(unix)]
fn current_umask() -> u32 {
    unsafe {
        let current = libc::umask(0o022);
        libc::umask(current);
        current as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_s3_and_filesystem_are_touched() {
        assert!(applies(StorageBackend::Filesystem, None));
        assert!(applies(StorageBackend::S3, Some("public-read")));
        assert!(!applies(StorageBackend::S3, Some("")));
        assert!(!applies(StorageBackend::Fog, None));
        assert!(!applies(StorageBackend::Azure, None));
    }

    #[test]
    fn the_acl_is_the_configured_one_only_when_going_public() {
        assert_eq!(s3_acl(Direction::Public, "public-read"), "public-read");
        assert_eq!(s3_acl(Direction::Private, "public-read"), "private");
    }

    #[test]
    fn the_mask_drops_the_umask_bits() {
        assert_eq!(filesystem_mask(Direction::Public, 0o022), 0o644);
        assert_eq!(filesystem_mask(Direction::Private, 0o022), 0o600);
        assert_eq!(filesystem_mask(Direction::Public, 0o000), 0o666);
    }
}
