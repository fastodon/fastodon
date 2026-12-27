use crate::vendor::ruby_string::is_blank;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Assigned<'a> {
    Nil,
    EmptyString,
    File {
        path: &'a Path,
    },
    UploadedFile {
        path: &'a Path,
        original_filename: &'a str,
        claimed_content_type: &'a str,
    },
    Attachment {
        path: &'a Path,
        original_filename: &'a str,
        content_type: &'a str,
    },
    DataUri(&'a str),
    Response(ResponseWithLimit<'a>),
}

#[derive(Debug)]
pub struct ResponseWithLimit<'a> {
    pub body: &'a [u8],
    pub limit: usize,
    pub content_disposition: Option<&'a str>,
    pub uri_path: &'a str,
    pub content_length: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adapter {
    EmptyString,
    File,
    Nil,
    Attachment,
    UploadedFile,
    DataUri,
    Response,
}

impl Adapter {
    pub fn class_name(self) -> &'static str {
        match self {
            Adapter::EmptyString => "Paperclip::EmptyStringAdapter",
            Adapter::File => "Paperclip::FileAdapter",
            Adapter::Nil => "Paperclip::NilAdapter",
            Adapter::Attachment => "Paperclip::AttachmentAdapter",
            Adapter::UploadedFile => "Paperclip::UploadedFileAdapter",
            Adapter::DataUri => "Paperclip::DataUriAdapter",
            Adapter::Response => "Paperclip::ResponseWithLimitAdapter",
        }
    }
}

pub fn handler_for(assigned: &Assigned<'_>) -> Adapter {
    match assigned {
        Assigned::EmptyString => Adapter::EmptyString,
        Assigned::File { .. } => Adapter::File,
        Assigned::Nil => Adapter::Nil,
        Assigned::Attachment { .. } => Adapter::Attachment,
        Assigned::UploadedFile { .. } => Adapter::UploadedFile,
        Assigned::DataUri(_) => Adapter::DataUri,
        Assigned::Response(_) => Adapter::Response,
    }
}

pub fn data_uri_payload(value: &str) -> Option<&str> {
    let rest = value.strip_prefix("data:")?;
    let (media_type, payload) = rest.split_once(";base64,")?;
    if !media_type.is_empty() {
        let (kind, subtype) = media_type.split_once('/')?;
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if kind.is_empty() || !kind.chars().all(|c| word(c) || c == '-') {
            return None;
        }
        if subtype.is_empty()
            || !subtype
                .chars()
                .all(|c| word(c) || c == '-' || c == '+' || c == '.')
        {
            return None;
        }
    }
    Some(payload)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub adapter: Adapter,
    pub original_filename: String,
    pub content_type: Option<String>,
    pub size: usize,
    pub bytes: Vec<u8>,
}

impl Staged {
    /// Writes the download into a new temporary directory and detects its content type, as
    /// the attachment's adapter does. The file goes away when the returned directory drops.
    pub async fn write_to_tempdir(&self) -> std::io::Result<(tempfile::TempDir, PathBuf, String)> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(&self.original_filename);
        tokio::fs::write(&path, &self.bytes).await?;
        let detected = super::content_type_detector::detect_detached(&path).await;
        Ok((directory, path, detected))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFile {
    pub adapter: Adapter,
    pub original_filename: String,
    pub content_type: String,
    pub size: usize,
    pub path: PathBuf,
}

pub async fn stage_to_file(assigned: &Assigned<'_>, directory: &Path) -> Result<StagedFile, Error> {
    let staged = match file_source(assigned) {
        Some(source) => {
            let bytes = tokio::fs::read(source.path).await.map_err(io_error)?;
            source.stage(bytes)
        }
        None => stage_in_memory(assigned)?,
    };
    let name = std::path::Path::new(&staged.original_filename)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "data".to_owned());
    let path = directory.join(name);
    tokio::fs::write(&path, &staged.bytes)
        .await
        .map_err(io_error)?;

    let content_type = match staged.content_type.clone() {
        Some(content_type) => content_type,
        None => super::content_type_detector::detect_detached(&path).await,
    };

    Ok(StagedFile {
        adapter: staged.adapter,
        original_filename: staged.original_filename,
        content_type,
        size: staged.size,
        path,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("Body size exceeds limit of {limit}")]
    LengthValidation { limit: usize },
    #[error("not an assignment")]
    NotAnAssignment,
    #[error("I/O error: {0}")]
    Io(String),
}

struct FileSource<'a> {
    adapter: Adapter,
    path: &'a Path,
    original_filename: String,
    content_type: Option<String>,
}

impl FileSource<'_> {
    fn stage(self, bytes: Vec<u8>) -> Staged {
        Staged {
            adapter: self.adapter,
            original_filename: self.original_filename,
            content_type: self.content_type,
            size: bytes.len(),
            bytes,
        }
    }
}

fn io_error(error: std::io::Error) -> Error {
    Error::Io(error.to_string())
}

fn file_source<'a>(assigned: &Assigned<'a>) -> Option<FileSource<'a>> {
    let adapter = handler_for(assigned);
    let (path, original_filename, content_type) = match assigned {
        Assigned::File { path } => (*path, restrict(&file_basename(path)), None),
        Assigned::UploadedFile {
            path,
            original_filename,
            claimed_content_type: _,
        } => (*path, restrict(original_filename), None),
        Assigned::Attachment {
            path,
            original_filename,
            content_type,
        } => (
            *path,
            restrict(original_filename),
            Some((*content_type).to_owned()),
        ),
        Assigned::Nil | Assigned::EmptyString | Assigned::DataUri(_) | Assigned::Response(_) => {
            return None
        }
    };
    Some(FileSource {
        adapter,
        path,
        original_filename,
        content_type,
    })
}

pub fn stage(assigned: &Assigned<'_>) -> Result<Staged, Error> {
    match file_source(assigned) {
        Some(source) => {
            let bytes = std::fs::read(source.path).map_err(io_error)?;
            Ok(source.stage(bytes))
        }
        None => stage_in_memory(assigned),
    }
}

fn stage_in_memory(assigned: &Assigned<'_>) -> Result<Staged, Error> {
    let adapter = handler_for(assigned);
    match assigned {
        Assigned::DataUri(value) => {
            let payload = data_uri_payload(value).unwrap_or("");
            let bytes = crate::vendor::base64::decode64(payload);
            Ok(Staged {
                adapter,
                original_filename: "data".to_owned(),
                content_type: None,
                size: bytes.len(),
                bytes,
            })
        }

        Assigned::Response(response) => stage_response(adapter, response),
        _ => Err(Error::NotAnAssignment),
    }
}

fn stage_response(adapter: Adapter, response: &ResponseWithLimit<'_>) -> Result<Staged, Error> {
    if response
        .content_length
        .is_some_and(|length| length > response.limit)
    {
        return Err(Error::LengthValidation {
            limit: response.limit,
        });
    }
    if response.body.len() > response.limit {
        return Err(Error::LengthValidation {
            limit: response.limit,
        });
    }

    Ok(Staged {
        adapter,
        original_filename: truncated_filename(response),
        content_type: None,
        size: response.body.len(),
        bytes: response.body.to_vec(),
    })
}

pub fn truncated_filename(response: &ResponseWithLimit<'_>) -> String {
    let from_disposition = response
        .content_disposition
        .and_then(filename_from_content_disposition)
        .filter(|name| !is_blank(name));
    let from_path = response
        .uri_path
        .split('/')
        .rfind(|part| !part.is_empty())
        .filter(|name| !is_blank(name))
        .map(str::to_owned);
    let filename = from_disposition
        .or(from_path)
        .unwrap_or_else(|| "data".to_owned());

    let extension = extname(&filename);
    let stem = basename(&filename, extension);
    let head: String = stem.chars().take(20).collect();
    let tail: String = extension.chars().take(5).collect();
    let joined: String = [head, tail]
        .into_iter()
        .filter(|part| !is_blank(part))
        .collect();
    restrict(&joined)
}

fn filename_from_content_disposition(disposition: &str) -> Option<String> {
    let start = disposition.find("filename=\"")? + "filename=\"".len();
    let rest = &disposition[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn extname(filename: &str) -> &str {
    let component = last_component(filename);
    match component.rfind('.') {
        Some(0) | None => "",
        Some(index) => &component[index..],
    }
}

fn basename<'a>(filename: &'a str, suffix: &str) -> &'a str {
    let component = last_component(filename);
    if !suffix.is_empty() && component.len() > suffix.len() {
        if let Some(stripped) = component.strip_suffix(suffix) {
            return stripped;
        }
    }
    component
}

fn last_component(filename: &str) -> &str {
    let trimmed = filename.trim_end_matches('/');
    if trimmed.is_empty() {
        return if filename.is_empty() { "" } else { "/" };
    }
    match trimmed.rfind('/') {
        Some(index) => &trimmed[index + 1..],
        None => trimmed,
    }
}

fn restrict(filename: &str) -> String {
    filename.replace(['/', ':'], "_")
}

fn file_basename(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_uri_pattern_accepts_an_absent_media_type_and_spans_newlines() {
        assert_eq!(data_uri_payload("data:image/png;base64,AAAA"), Some("AAAA"));
        assert_eq!(data_uri_payload("data:;base64,AAAA"), Some("AAAA"));
        assert_eq!(
            data_uri_payload("data:image/svg+xml;base64,A\nB"),
            Some("A\nB")
        );
        assert_eq!(data_uri_payload("data:image/png;base64"), None);
        assert_eq!(data_uri_payload("notdata:image/png;base64,A"), None);
        assert_eq!(data_uri_payload("data:image;base64,A"), None);
        assert_eq!(data_uri_payload("data:im age/png;base64,A"), None);
    }

    #[test]
    fn an_empty_string_is_not_an_assignment_and_nil_clears() {
        assert_eq!(handler_for(&Assigned::EmptyString), Adapter::EmptyString);
        assert_eq!(handler_for(&Assigned::Nil), Adapter::Nil);
        assert_eq!(stage(&Assigned::EmptyString), Err(Error::NotAnAssignment));
        assert_eq!(stage(&Assigned::Nil), Err(Error::NotAnAssignment));
    }

    fn response<'a>(
        disposition: Option<&'a str>,
        path: &'a str,
        body: &'a [u8],
        limit: usize,
    ) -> ResponseWithLimit<'a> {
        ResponseWithLimit {
            body,
            limit,
            content_disposition: disposition,
            uri_path: path,
            content_length: Some(body.len()),
        }
    }

    #[test]
    fn the_downloaded_filename_is_truncated_asymmetrically() {
        let long = "abcdefghijklmnopqrstuvwxyz.jpeg";
        assert_eq!(
            truncated_filename(&response(None, &format!("/a/{long}"), b"", 10)),
            "abcdefghijklmnopqrst.jpeg"
        );
        assert_eq!(
            truncated_filename(&response(None, "/a/name.verylong", b"", 10)),
            "name.very"
        );
        assert_eq!(
            truncated_filename(&response(
                Some("attachment; filename=\"from-header.png\""),
                "/a/from-path.png",
                b"",
                10
            )),
            "from-header.png"
        );
        assert_eq!(truncated_filename(&response(None, "/", b"", 10)), "data");
        assert_eq!(
            truncated_filename(&response(None, "/a/.hidden", b"", 10)),
            ".hidden"
        );
        assert_eq!(
            truncated_filename(&response(
                Some("attachment; filename=\"../../etc/passwd\""),
                "/a/x",
                b"",
                10
            )),
            "passwd"
        );
        assert_eq!(
            truncated_filename(&response(Some("filename=\"/\""), "/a/x", b"", 10)),
            "_"
        );
        assert_eq!(truncated_filename(&response(None, "/a/x.", b"", 10)), "x.");
    }

    #[test]
    fn the_limit_is_checked_before_and_during_the_read() {
        let declared = ResponseWithLimit {
            body: b"short",
            limit: 4,
            content_disposition: None,
            uri_path: "/a/x.png",
            content_length: Some(1_000),
        };
        assert_eq!(
            stage(&Assigned::Response(declared)),
            Err(Error::LengthValidation { limit: 4 })
        );

        let exact = response(None, "/a/x.png", b"1234", 4);
        assert!(stage(&Assigned::Response(exact)).is_ok());

        let over = response(None, "/a/x.png", b"12345", 4);
        assert_eq!(
            stage(&Assigned::Response(over)),
            Err(Error::LengthValidation { limit: 4 })
        );
    }
}
