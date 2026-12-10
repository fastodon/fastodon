use crate::vendor::ruby_string::is_blank;
use std::time::Duration;

use sqlx::PgPool;

use crate::config::env::{self as env_config, Env};
use crate::support::paperclip::attachment::{
    Attachment, Error as AttachmentError, Options, Storage,
};
use crate::support::paperclip::storage::{Backend, Error as StorageError};
use crate::vendor::ruby_coerce;

pub use super::attachment_batch_data::{
    AttachedClass, ATTACHED_CLASSES, BASE_STYLES, NULLABLE_ATTRIBUTES,
};

pub fn limit(env: &Env) -> i64 {
    env_integer(env, "S3_BATCH_DELETE_LIMIT", 1000)
}

pub fn max_retry(env: &Env) -> i64 {
    env_integer(env, "S3_BATCH_DELETE_RETRY", 3)
}

fn env_integer(env: &Env, key: &str, default: i64) -> i64 {
    match env_config::get(env, key) {
        Some(value) => ruby_coerce::to_i(value),
        None => default,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unknown attached class {0}")]
    UnknownClass(String),
    #[error("attachment interpolation failed: {0:?}")]
    Attachment(AttachmentError),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("invalid slice size {0}")]
    InvalidSliceSize(i64),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

impl From<AttachmentError> for Error {
    fn from(value: AttachmentError) -> Self {
        Self::Attachment(value)
    }
}

pub trait AttachedRecord {
    fn id(&self) -> i64;
    fn attachment(&self, name: &str) -> Attachment;
}

pub fn attached_class(name: &str) -> Option<&'static AttachedClass> {
    ATTACHED_CLASSES.iter().find(|klass| klass.name == name)
}

pub struct AttachmentBatch<'a> {
    klass: &'static AttachedClass,
    records: &'a [&'a dyn AttachedRecord],
    storage_mode: Storage,
    options: &'a Options,
    limit: i64,
    max_retry: i64,
}

impl<'a> AttachmentBatch<'a> {
    pub fn new(
        klass_name: &str,
        records: &'a [&'a dyn AttachedRecord],
        options: &'a Options,
        env: &Env,
    ) -> Result<Self, Error> {
        Ok(Self {
            klass: attached_class(klass_name)
                .ok_or_else(|| Error::UnknownClass(klass_name.to_owned()))?,
            records,
            storage_mode: options.storage,
            options,
            limit: limit(env),
            max_retry: max_retry(env),
        })
    }

    pub fn klass(&self) -> &'static AttachedClass {
        self.klass
    }

    pub fn storage_mode(&self) -> Storage {
        self.storage_mode
    }

    pub fn attachment_names(&self) -> &'static [&'static str] {
        self.klass.attachment_names
    }

    pub fn ids(&self) -> Vec<i64> {
        self.records.iter().map(|record| record.id()).collect()
    }

    pub fn styles_for(&self, attachment: &Attachment) -> Vec<String> {
        let mut styles: Vec<String> = BASE_STYLES
            .iter()
            .map(|style| (*style).to_owned())
            .collect();
        for key in attachment.styles.keys() {
            if !styles.iter().any(|style| style == key) {
                styles.push(key.clone());
            }
        }
        styles
    }

    pub fn s3_keys(&self) -> Result<Vec<String>, Error> {
        let mut keys = Vec::new();
        for record in self.records {
            for name in self.klass.attachment_names {
                let attachment = record.attachment(name);
                if attachment_blank(&attachment) {
                    continue;
                }
                let styles = self.styles_for(&attachment);
                for style in styles {
                    keys.push(style_name_as_path(&attachment, self.options, &style)?);
                }
            }
        }
        Ok(keys)
    }

    pub fn key_slices(&self) -> Result<Vec<Vec<String>>, Error> {
        if self.limit <= 0 {
            return Err(Error::InvalidSliceSize(self.limit));
        }
        Ok(self
            .s3_keys()?
            .chunks(self.limit as usize)
            .map(<[String]>::to_vec)
            .collect())
    }

    pub async fn remove_files(&self, backend: &Backend) -> Result<(), Error> {
        let mut keys = Vec::new();

        for record in self.records {
            for name in self.klass.attachment_names {
                let attachment = record.attachment(name);
                if attachment_blank(&attachment) {
                    continue;
                }
                let styles = self.styles_for(&attachment);

                for style in &styles {
                    match self.storage_mode {
                        Storage::S3 => {
                            keys.push(style_name_as_path(&attachment, self.options, style)?);
                        }
                        Storage::Filesystem | Storage::Azure => {
                            if let Some(path) = attachment.path(self.options, Some(style))? {
                                backend.delete(&path).await?;
                            }
                        }
                        Storage::Fog => {
                            let Some(path) = attachment.path(self.options, Some(style))? else {
                                continue;
                            };
                            self.with_retries(|| backend.delete(&path)).await?;
                        }
                    }
                }
            }
        }

        if self.storage_mode != Storage::S3 {
            return Ok(());
        }

        if self.limit <= 0 {
            return Err(Error::InvalidSliceSize(self.limit));
        }

        for slice in keys.chunks(self.limit as usize) {
            self.with_retries(|| backend.delete_objects(slice, Duration::from_secs(120)))
                .await?;
        }

        Ok(())
    }

    async fn with_retries<F, Fut>(&self, mut call: F) -> Result<(), Error>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<(), StorageError>>,
    {
        let mut retries = 0i64;
        loop {
            match call().await {
                Ok(()) => return Ok(()),
                Err(error) => {
                    retries += 1;
                    if retries < self.max_retry {
                        tokio::time::sleep(Duration::from_secs(1 << retries)).await;
                    } else {
                        return Err(Error::Storage(error));
                    }
                }
            }
        }
    }

    pub async fn delete(&self, pool: &PgPool, backend: &Backend) -> Result<u64, Error> {
        self.remove_files(backend).await?;
        self.delete_all(pool).await
    }

    pub async fn clear(&self, pool: &PgPool, backend: &Backend) -> Result<u64, Error> {
        self.remove_files(backend).await?;
        self.update_all(pool).await
    }

    pub async fn delete_all(&self, pool: &PgPool) -> Result<u64, Error> {
        let statement = format!("DELETE FROM {} WHERE id = ANY($1)", self.klass.table);
        Ok(sqlx::query(sqlx::AssertSqlSafe(&*statement))
            .bind(self.ids())
            .execute(pool)
            .await?
            .rows_affected())
    }

    pub async fn update_all(&self, pool: &PgPool) -> Result<u64, Error> {
        let assignments = self
            .klass
            .nullified_attributes
            .iter()
            .map(|column| format!("{column} = NULL"))
            .collect::<Vec<_>>()
            .join(", ");
        let statement = format!(
            "UPDATE {} SET {assignments} WHERE id = ANY($1)",
            self.klass.table
        );
        Ok(sqlx::query(sqlx::AssertSqlSafe(&*statement))
            .bind(self.ids())
            .execute(pool)
            .await?
            .rows_affected())
    }

    pub fn nullified_attributes(&self) -> &'static [&'static str] {
        self.klass.nullified_attributes
    }
}

pub fn attachment_blank(attachment: &Attachment) -> bool {
    match attachment.original_filename.as_deref() {
        None => true,
        Some(name) => is_blank(name),
    }
}

pub fn style_name_as_path(
    attachment: &Attachment,
    options: &Options,
    style: &str,
) -> Result<String, Error> {
    let path = attachment.path(options, Some(style))?.unwrap_or_default();
    Ok(match path.strip_prefix('/') {
        Some(rest) => rest.to_owned(),
        None => path,
    })
}

impl AttachedRecord for crate::models::account::AccountRow {
    fn id(&self) -> i64 {
        self.id
    }

    fn attachment(&self, name: &str) -> Attachment {
        match name {
            "avatar" => self.avatar_attachment(),
            "header" => self.header_attachment(),
            other => unreachable!("Account has no attachment {other}"),
        }
    }
}

impl AttachedRecord for crate::models::custom_emoji::CustomEmojiRow {
    fn id(&self) -> i64 {
        self.id
    }

    fn attachment(&self, name: &str) -> Attachment {
        match name {
            "image" => self.image_attachment(),
            other => unreachable!("CustomEmoji has no attachment {other}"),
        }
    }
}

impl AttachedRecord for crate::models::media_attachment::MediaAttachmentRow {
    fn id(&self) -> i64 {
        self.id
    }

    fn attachment(&self, name: &str) -> Attachment {
        match name {
            "file" => self.file_attachment(),
            "thumbnail" => self.thumbnail_attachment(),
            other => unreachable!("MediaAttachment has no attachment {other}"),
        }
    }
}

impl AttachedRecord for crate::models::preview_card::PreviewCard {
    fn id(&self) -> i64 {
        self.id
    }

    fn attachment(&self, name: &str) -> Attachment {
        match name {
            "image" => self.image_attachment(),
            other => unreachable!("PreviewCard has no attachment {other}"),
        }
    }
}
