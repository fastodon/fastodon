use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("NotIdentifiedByImageMagickError")]
pub struct NotIdentifiedByImageMagickError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub width: u32,
    pub height: u32,
}

pub fn from_bytes(bytes: &[u8]) -> Result<Geometry, NotIdentifiedByImageMagickError> {
    let (width, height) =
        crate::vendor::fast_image::size(bytes).ok_or(NotIdentifiedByImageMagickError)?;
    Ok(Geometry { width, height })
}

pub fn from_file(path: impl AsRef<Path>) -> Result<Geometry, NotIdentifiedByImageMagickError> {
    let bytes = std::fs::read(path).map_err(|_| NotIdentifiedByImageMagickError)?;
    from_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unidentifiable_file_raises_the_paperclip_error() {
        assert_eq!(from_bytes(b"nope"), Err(NotIdentifiedByImageMagickError));
        assert_eq!(
            from_file("/nonexistent/path.png"),
            Err(NotIdentifiedByImageMagickError)
        );
    }
}
