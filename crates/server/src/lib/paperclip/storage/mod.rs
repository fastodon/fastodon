pub mod azure;
pub mod http;
pub mod s3;
pub mod swift;

use std::path::Path;

use crate::config::paperclip::Client;

pub(crate) fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expires {
    In(i64),
    At(i64),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Http(#[from] http::Error),
    #[error("storage service returned {status}: {body}")]
    Service { status: u16, body: String },
    #[error("missing required :bucket option")]
    MissingBucket,
    #[error("missing required :container option")]
    MissingContainer,
    #[error("storage misconfigured: {0}")]
    Config(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("networking error: {0}")]
    Networking(String),
}

#[derive(Debug, Clone)]
pub enum Backend {
    Filesystem,
    S3(s3::Store),
    Swift(swift::Store),
    Azure(azure::Store),
}

impl Backend {
    pub fn new(client: &Client) -> Result<Self, Error> {
        Ok(match client {
            Client::Filesystem => Backend::Filesystem,
            Client::S3(client) => Backend::S3(s3::Store::new(client)?),
            Client::Swift(client) => Backend::Swift(swift::Store::new(client)?),
            Client::Azure(client) => Backend::Azure(azure::Store::new(client)?),
        })
    }

    pub async fn put_acl(&self, key: &str, acl: &str) -> Result<(), Error> {
        let acl = acl.to_owned();
        self.run(key, move |backend, key| backend.put_acl_blocking(key, &acl))
            .await
    }

    pub async fn put(
        &self,
        key: &str,
        body: Vec<u8>,
        content_type: Option<&str>,
    ) -> Result<(), Error> {
        let content_type = content_type.map(str::to_owned);
        self.run(key, move |backend, key| {
            backend.put_blocking(key, &body, content_type.as_deref())
        })
        .await
    }

    pub async fn put_file(
        &self,
        key: &str,
        path: &Path,
        content_type: Option<&str>,
    ) -> Result<(), Error> {
        let path = path.to_path_buf();
        let content_type = content_type.map(str::to_owned);
        self.run(key, move |backend, key| {
            let body = std::fs::read(&path).map_err(|error| Error::Io(error.to_string()))?;
            backend.put_blocking(key, &body, content_type.as_deref())
        })
        .await
    }

    pub async fn delete(&self, key: &str) -> Result<(), Error> {
        self.run(key, |backend, key| backend.delete_blocking(key))
            .await
    }

    pub async fn delete_objects(
        &self,
        keys: &[String],
        read_timeout: std::time::Duration,
    ) -> Result<(), Error> {
        let backend = self.clone();
        let keys = keys.to_vec();
        crate::app::lib::request::detached(move || {
            backend.delete_objects_blocking(&keys, read_timeout)
        })
        .await
    }

    pub async fn copy_to_local_file(&self, key: &str, destination: &Path) -> Result<bool, Error> {
        let destination = destination.to_path_buf();
        self.run(key, move |backend, key| {
            backend.copy_to_local_file_blocking(key, &destination)
        })
        .await
    }

    pub async fn read(&self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        self.run(key, |backend, key| {
            let staging = tempfile::tempdir().map_err(|error| Error::Io(error.to_string()))?;
            let destination = staging.path().join("payload");
            if !backend.copy_to_local_file_blocking(key, &destination)? {
                return Ok(None);
            }
            std::fs::read(&destination)
                .map(Some)
                .map_err(|error| Error::Io(error.to_string()))
        })
        .await
    }

    async fn run<T: Send + 'static>(
        &self,
        key: &str,
        work: impl FnOnce(&Backend, &str) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let backend = self.clone();
        let key = key.to_owned();
        crate::app::lib::request::detached(move || work(&backend, &key)).await
    }

    fn put_acl_blocking(&self, key: &str, acl: &str) -> Result<(), Error> {
        match self {
            Backend::S3(store) => store.put_acl(key, acl),
            _ => Ok(()),
        }
    }

    fn put_blocking(
        &self,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
    ) -> Result<(), Error> {
        match self {
            Backend::Filesystem => filesystem_put(key, body),
            Backend::S3(store) => store.put(key, body, content_type),
            Backend::Swift(store) => store.put(key, body, content_type),
            Backend::Azure(store) => store.put(key, body, content_type),
        }
    }

    fn delete_blocking(&self, key: &str) -> Result<(), Error> {
        match self {
            Backend::Filesystem => filesystem_delete(key),
            Backend::S3(store) => store.delete(key),
            Backend::Swift(store) => store.delete(key),
            Backend::Azure(store) => store.delete(key),
        }
    }

    fn delete_objects_blocking(
        &self,
        keys: &[String],
        read_timeout: std::time::Duration,
    ) -> Result<(), Error> {
        match self {
            Backend::S3(store) => store.delete_objects(keys, read_timeout),
            _ => {
                for key in keys {
                    self.delete_blocking(key)?;
                }
                Ok(())
            }
        }
    }

    fn copy_to_local_file_blocking(&self, key: &str, destination: &Path) -> Result<bool, Error> {
        match self {
            Backend::Filesystem => match std::fs::copy(key, destination) {
                Ok(_) => Ok(true),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(Error::Io(error.to_string())),
            },
            Backend::S3(store) => store.copy_to_local_file(key, destination),
            Backend::Swift(store) => store.copy_to_local_file(key, destination),
            Backend::Azure(store) => store.copy_to_local_file(key, destination),
        }
    }

    pub fn fog_public_url(&self, key: &str) -> Option<Result<String, Error>> {
        match self {
            Backend::Swift(store) => Some(store.public_url(key)),
            _ => None,
        }
    }

    pub fn expiring_url(&self, key: &str, expires: Expires) -> Result<String, Error> {
        match self {
            Backend::Filesystem => Err(Error::Config(
                "filesystem storage has no expiring_url".to_owned(),
            )),
            Backend::S3(store) => Ok(store.expiring_url(key, expires)),
            Backend::Swift(store) => store.expiring_url(key, expires),
            Backend::Azure(store) => Ok(store.expiring_url(key, expires)),
        }
    }
}

fn filesystem_put(path: &str, body: &[u8]) -> Result<(), Error> {
    let destination = Path::new(path);
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| Error::Io(error.to_string()))?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| Error::Io(error.to_string()))?;
    std::io::Write::write_all(&mut temporary, body)
        .map_err(|error| Error::Io(error.to_string()))?;
    temporary
        .persist(destination)
        .map_err(|error| Error::Io(error.error.to_string()))?;
    Ok(())
}

fn filesystem_delete(path: &str) -> Result<(), Error> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(Error::Io(error.to_string())),
    }
    let mut directory = Path::new(path).parent().map(Path::to_path_buf);
    while let Some(current) = directory {
        if std::fs::remove_dir(&current).is_err() {
            break;
        }
        directory = current.parent().map(Path::to_path_buf);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filesystem_writes_atomically_and_prunes_on_delete() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("a/b/c.bin");
        let key = path.to_str().unwrap();
        filesystem_put(key, b"first").unwrap();
        filesystem_put(key, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");

        filesystem_delete(key).unwrap();
        assert!(!path.exists());
        assert!(!root.path().join("a").exists());
        filesystem_delete(key).unwrap();
    }
}
