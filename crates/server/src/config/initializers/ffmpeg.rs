use super::env::{self, Env};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegConfig {
    pub ffmpeg_binary: String,
    pub ffprobe_binary: String,
}

impl FfmpegConfig {
    pub fn resolve(environment: &Env) -> Self {
        Self {
            ffmpeg_binary: env::fetch(environment, "FFMPEG_BINARY", "ffmpeg").to_owned(),
            ffprobe_binary: env::fetch(environment, "FFPROBE_BINARY", "ffprobe").to_owned(),
        }
    }

    pub fn from_process() -> Self {
        Self::resolve(env::process())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_binaries_default_to_the_bare_names() {
        let config = FfmpegConfig::resolve(&Env::new());
        assert_eq!(config.ffmpeg_binary, "ffmpeg");
        assert_eq!(config.ffprobe_binary, "ffprobe");
    }

    #[test]
    fn the_environment_overrides_both() {
        let config = FfmpegConfig::resolve(&Env::from([
            ("FFMPEG_BINARY".to_owned(), "/opt/bin/ffmpeg".to_owned()),
            ("FFPROBE_BINARY".to_owned(), "/opt/bin/ffprobe".to_owned()),
        ]));
        assert_eq!(config.ffmpeg_binary, "/opt/bin/ffmpeg");
        assert_eq!(config.ffprobe_binary, "/opt/bin/ffprobe");
    }
}
