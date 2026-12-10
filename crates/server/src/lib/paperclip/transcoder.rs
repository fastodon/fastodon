use std::path::Path;
use std::process::Command;

use crate::app::lib::video_metadata_extractor::{extract_blocking, VideoMetadata};

pub const BITS_PER_PIXEL: f64 = 0.11;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConvertOptions {
    pub input: Vec<(String, String)>,
    pub output: Vec<(String, String)>,
}

impl ConvertOptions {
    pub fn output(pairs: &[(&str, &str)]) -> Self {
        Self {
            input: Vec::new(),
            output: pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passthrough {
    pub video_codecs: Vec<Option<String>>,
    pub audio_codecs: Vec<Option<String>>,
    pub colorspaces: Vec<Option<String>>,
    pub format: Option<String>,
    pub time: Option<i64>,
    pub convert_options: ConvertOptions,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub format: Option<String>,
    pub time: Option<i64>,
    pub passthrough: Option<Passthrough>,
    pub convert_options: ConvertOptions,
    pub vfr_frame_rate_threshold: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Unsupported(String),
    Failed(String),
    CommandNotFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub is_gifv: bool,
}

fn codec(value: Option<&serde_json::Value>) -> Option<String> {
    match value {
        Some(serde_json::Value::String(text)) => Some(text.clone()),
        Some(serde_json::Value::Null) | None => None,
        Some(other) => Some(other.to_string()),
    }
}

fn dimension(value: Option<&serde_json::Value>) -> f64 {
    value
        .map(|value| match value {
            serde_json::Value::Number(number) => number.as_f64().unwrap_or(0.0),
            serde_json::Value::String(text) => crate::vendor::ruby_coerce::to_f(text),
            _ => 0.0,
        })
        .unwrap_or(0.0)
}

pub fn eligible_to_passthrough(
    passthrough: Option<&Passthrough>,
    metadata: &VideoMetadata,
) -> bool {
    let Some(passthrough) = passthrough else {
        return false;
    };
    passthrough
        .video_codecs
        .contains(&codec(metadata.video_codec.as_ref()))
        && passthrough
            .audio_codecs
            .contains(&codec(metadata.audio_codec.as_ref()))
        && passthrough
            .colorspaces
            .contains(&codec(metadata.colorspace.as_ref()))
}

fn is_still_format(format: &str) -> bool {
    format.ends_with("jpg")
        || format.ends_with("jpeg")
        || format.ends_with("png")
        || format.ends_with("gif")
}

pub fn make(
    input: &Path,
    output: &Path,
    options: &Options,
    ffmpeg_binary: &Path,
    ffprobe_binary: &Path,
    video_limit: usize,
) -> Result<Outcome, Error> {
    let metadata = extract_blocking(input, ffprobe_binary).map_err(|_| Error::CommandNotFound)?;
    if !metadata.valid() {
        return Err(Error::Unsupported(format!(
            "Error while transcoding {}: unsupported file",
            input.display()
        )));
    }

    let outcome = Outcome {
        is_gifv: codec(metadata.audio_codec.as_ref()).is_none(),
    };

    let passthrough = eligible_to_passthrough(options.passthrough.as_ref(), &metadata);
    let (format, time, convert_options) = if passthrough {
        let carried = options.passthrough.as_ref().expect("checked above");
        (
            carried.format.clone().or_else(|| options.format.clone()),
            carried.time.or(options.time).unwrap_or(3),
            carried.convert_options.clone(),
        )
    } else {
        (
            options.format.clone(),
            options.time.unwrap_or(3),
            options.convert_options.clone(),
        )
    };

    let mut input_options = convert_options.input.clone();
    let mut output_options = convert_options.output.clone();

    match format.as_deref() {
        Some(value) if is_still_format(value) => {
            set(&mut input_options, "ss", &time.to_string());
            set(&mut output_options, "f", "image2");
            set(&mut output_options, "vframes", "1");
        }
        Some("mp4") if !passthrough => {
            let size_limit_in_bits = (video_limit as f64) * 8.0;
            let width = dimension(metadata.width.as_ref());
            let height = dimension(metadata.height.as_ref());
            let desired_bitrate = (width * height * 30.0 * BITS_PER_PIXEL).floor() as i64;
            let duration = metadata.duration.unwrap_or(0.0).max(1.0);
            let maximum_bitrate = (size_limit_in_bits / duration).floor() as i64 - 192_000;
            let bitrate = desired_bitrate.min(maximum_bitrate);

            set(&mut output_options, "b:v", &bitrate.to_string());
            set(
                &mut output_options,
                "maxrate",
                &(bitrate + 192_000).to_string(),
            );
            set(&mut output_options, "bufsize", &(bitrate * 5).to_string());

            if high_vfr(options.vfr_frame_rate_threshold, &metadata) {
                set(&mut output_options, "fps_mode", "vfr");
            }
        }
        _ => {}
    }

    let mut command = Command::new(ffmpeg_binary);
    command.arg("-nostdin");
    for (key, value) in &input_options {
        command.arg(format!("-{key}")).arg(value);
    }
    command.arg("-i").arg(input);
    for (key, value) in &output_options {
        command.arg(format!("-{key}")).arg(value);
    }
    command.arg("-y").arg(output);

    match command.output() {
        Ok(result) if result.status.success() => Ok(outcome),
        Ok(result) => Err(Error::Failed(format!(
            "Error while transcoding {}: {}",
            input
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default(),
            String::from_utf8_lossy(&result.stderr).trim()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(Error::CommandNotFound),
        Err(error) => Err(Error::Failed(format!(
            "Error while transcoding {}: {error}",
            input
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
        ))),
    }
}

fn high_vfr(threshold: Option<i64>, metadata: &VideoMetadata) -> bool {
    let (Some(threshold), Some(rate)) = (threshold, metadata.r_frame_rate) else {
        return false;
    };
    rate.numerator > threshold.saturating_mul(rate.denominator)
}

fn set(options: &mut Vec<(String, String)>, key: &str, value: &str) {
    match options.iter_mut().find(|(name, _)| name == key) {
        Some(entry) => entry.1 = value.to_owned(),
        None => options.push((key.to_owned(), value.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(video: &str, audio: Option<&str>, colorspace: &str) -> VideoMetadata {
        VideoMetadata {
            video_codec: Some(serde_json::Value::String(video.to_owned())),
            audio_codec: audio.map(|codec| serde_json::Value::String(codec.to_owned())),
            colorspace: Some(serde_json::Value::String(colorspace.to_owned())),
            ..Default::default()
        }
    }

    fn passthrough() -> Passthrough {
        Passthrough {
            video_codecs: vec![Some("h264".to_owned())],
            audio_codecs: vec![Some("aac".to_owned()), None],
            colorspaces: vec![Some("yuv420p".to_owned()), Some("yuvj420p".to_owned())],
            format: Some("mp4".to_owned()),
            time: None,
            convert_options: ConvertOptions::output(&[("c:v", "copy")]),
        }
    }

    #[test]
    fn every_member_must_match_for_passthrough() {
        let options = passthrough();
        assert!(eligible_to_passthrough(
            Some(&options),
            &metadata("h264", Some("aac"), "yuv420p")
        ));
        assert!(eligible_to_passthrough(
            Some(&options),
            &metadata("h264", None, "yuvj420p")
        ));
        assert!(!eligible_to_passthrough(
            Some(&options),
            &metadata("vp9", Some("aac"), "yuv420p")
        ));
        assert!(!eligible_to_passthrough(
            Some(&options),
            &metadata("h264", Some("mp3"), "yuv420p")
        ));
        assert!(!eligible_to_passthrough(
            Some(&options),
            &metadata("h264", Some("aac"), "yuv444p")
        ));
        assert!(!eligible_to_passthrough(
            None,
            &metadata("h264", Some("aac"), "yuv420p")
        ));
    }

    #[test]
    fn a_missing_audio_stream_is_what_makes_a_video_a_gifv() {
        assert!(codec(metadata("h264", None, "yuv420p").audio_codec.as_ref()).is_none());
        assert!(codec(
            metadata("h264", Some("aac"), "yuv420p")
                .audio_codec
                .as_ref()
        )
        .is_some());
    }

    #[test]
    fn the_vfr_threshold_compares_the_raw_frame_rate() {
        let mut data = metadata("h264", Some("aac"), "yuv420p");
        data.r_frame_rate = crate::app::lib::video_metadata_extractor::Rational::from_pair(241, 2);
        assert!(high_vfr(Some(120), &data));
        data.r_frame_rate = crate::app::lib::video_metadata_extractor::Rational::from_pair(240, 2);
        assert!(!high_vfr(Some(120), &data));
        assert!(!high_vfr(None, &data));
    }

    #[test]
    fn the_still_formats_are_the_frame_grab_branch() {
        assert!(is_still_format("png"));
        assert!(is_still_format("jpg"));
        assert!(is_still_format("jpeg"));
        assert!(is_still_format("gif"));
        assert!(!is_still_format("mp4"));
        assert!(!is_still_format("mp3"));
    }
}
