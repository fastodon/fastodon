use std::process::Command;

pub const MINIMUM_VERSION: (u64, u64) = (8, 13);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("libvips could not be executed")]
    Unavailable,
    #[error("libvips returned an invalid version")]
    InvalidVersion,
    #[error("incompatible libvips version {0}; 8.13 or newer is required")]
    Incompatible(String),
}

pub fn parse_version(output: &str) -> Option<(u64, u64)> {
    let version = output.trim().strip_prefix("vips-").unwrap_or(output.trim());
    let mut parts = version.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

pub fn configure() -> Result<(), Error> {
    std::env::set_var("VIPS_BLOCK_UNTRUSTED", "true");
    let output = Command::new("vips")
        .arg("--version")
        .output()
        .map_err(|_| Error::Unavailable)?;
    if !output.status.success() {
        return Err(Error::Unavailable);
    }
    let rendered = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let version = parse_version(&rendered).ok_or(Error::InvalidVersion)?;
    if version < MINIMUM_VERSION {
        return Err(Error::Incompatible(rendered));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libvips_version_parsing_enforces_the_initializer_floor() {
        assert_eq!(parse_version("vips-8.13.0\n"), Some((8, 13)));
        assert_eq!(parse_version("8.17.1"), Some((8, 17)));
        assert_eq!(parse_version("vips-invalid"), None);
        assert!((8, 12) < MINIMUM_VERSION);
        assert!((8, 13) >= MINIMUM_VERSION);
    }
}
