use serde_json::Value;

use crate::vendor::ruby_coerce;

#[derive(Debug, thiserror::Error)]
#[error("Could not run the `ffprobe` command. Please install ffmpeg.")]
pub struct CommandNotFoundError;

pub async fn extract(
    path: &std::path::Path,
    ffprobe_binary: &std::path::Path,
) -> Result<VideoMetadata, CommandNotFoundError> {
    let output = match tokio::process::Command::new(ffprobe_binary)
        .arg("-i")
        .arg(path)
        .args([
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_error",
            "-loglevel",
            "fatal",
        ])
        .output()
        .await
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(CommandNotFoundError);
        }
        Err(_) => {
            return Ok(VideoMetadata {
                invalid: true,
                ..Default::default()
            });
        }
    };
    if !output.status.success() {
        return Ok(VideoMetadata {
            invalid: true,
            ..Default::default()
        });
    }
    Ok(parse(&String::from_utf8_lossy(&output.stdout)))
}

pub fn extract_blocking(
    path: &std::path::Path,
    ffprobe_binary: &std::path::Path,
) -> Result<VideoMetadata, CommandNotFoundError> {
    let output = match std::process::Command::new(ffprobe_binary)
        .arg("-i")
        .arg(path)
        .args([
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_error",
            "-loglevel",
            "fatal",
        ])
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(CommandNotFoundError);
        }
        Err(_) => {
            return Ok(VideoMetadata {
                invalid: true,
                ..Default::default()
            });
        }
    };
    if !output.status.success() {
        return Ok(VideoMetadata {
            invalid: true,
            ..Default::default()
        });
    }
    Ok(parse(&String::from_utf8_lossy(&output.stdout)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rational {
    pub numerator: i64,
    pub denominator: i64,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Rational {
    pub fn from_pair(num: i64, den: i64) -> Option<Rational> {
        Self::new(num, den)
    }

    fn new(num: i64, den: i64) -> Option<Rational> {
        if den == 0 {
            return None;
        }
        let g = gcd(num.unsigned_abs(), den.unsigned_abs()) as i64;
        let (mut numerator, mut denominator) = (num / g, den / g);
        if denominator < 0 {
            numerator = -numerator;
            denominator = -denominator;
        }
        Some(Rational {
            numerator,
            denominator,
        })
    }

    pub fn floor(&self) -> i64 {
        self.numerator.div_euclid(self.denominator)
    }

    pub fn to_ruby_string(&self) -> String {
        format!("{}/{}", self.numerator, self.denominator)
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct VideoMetadata {
    pub invalid: bool,
    pub duration: Option<f64>,
    pub bitrate: Option<i64>,
    pub video_codec: Option<Value>,
    pub audio_codec: Option<Value>,
    pub colorspace: Option<Value>,
    pub width: Option<Value>,
    pub height: Option<Value>,
    pub frame_rate: Option<Rational>,
    pub r_frame_rate: Option<Rational>,
}

impl VideoMetadata {
    pub fn valid(&self) -> bool {
        !self.invalid
    }
}

fn value_or_nil(v: Option<&Value>) -> Option<Value> {
    match v {
        None | Some(Value::Null) => None,
        Some(x) => Some(x.clone()),
    }
}

fn value_to_f(v: Option<&Value>) -> f64 {
    match v {
        None | Some(Value::Null) => 0.0,
        Some(Value::String(s)) => ruby_coerce::to_f(s),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(_) => 0.0,
    }
}

fn value_to_i(v: Option<&Value>) -> i64 {
    match v {
        None | Some(Value::Null) => 0,
        Some(Value::String(s)) => ruby_coerce::to_i(s),
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.trunc() as i64))
            .unwrap_or(0),
        Some(_) => 0,
    }
}

fn parse_framerate(v: Option<&Value>) -> Option<Rational> {
    let s = match v {
        Some(Value::String(s)) => s.as_str(),
        _ => return None,
    };
    let t = s.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'));
    let (num, den) = match t.split_once('/') {
        Some((a, b)) => (parse_strict_int(a)?, parse_strict_int(b)?),
        None => (parse_strict_int(t)?, 1),
    };
    Rational::new(num, den)
}

fn parse_strict_int(s: &str) -> Option<i64> {
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i64>().ok()
}

fn is_codec_type(stream: &Value, kind: &str) -> bool {
    stream.get("codec_type").and_then(Value::as_str) == Some(kind)
}

fn has_90_rotation(side_data_list: Option<&Value>) -> bool {
    let Some(list) = side_data_list.and_then(Value::as_array) else {
        return false;
    };
    list.iter().any(|x| {
        x.get("rotation")
            .and_then(Value::as_i64)
            .is_some_and(|r| r.abs() == 90)
    })
}

pub fn parse(body: &str) -> VideoMetadata {
    match serde_json::from_str::<Value>(body) {
        Ok(json) => parse_metadata(&json),
        Err(_) => VideoMetadata {
            invalid: true,
            ..Default::default()
        },
    }
}

pub fn parse_metadata(metadata: &Value) -> VideoMetadata {
    let mut m = VideoMetadata::default();
    let Some(obj) = metadata.as_object() else {
        return m;
    };

    if let Some(format) = obj.get("format").and_then(Value::as_object) {
        m.duration = Some(value_to_f(format.get("duration")));
        m.bitrate = Some(value_to_i(format.get("bit_rate")));
    }

    if let Some(streams) = obj.get("streams").and_then(Value::as_array) {
        if let Some(video) = streams.iter().find(|s| is_codec_type(s, "video")) {
            m.video_codec = value_or_nil(video.get("codec_name"));
            m.colorspace = value_or_nil(video.get("pix_fmt"));
            m.width = value_or_nil(video.get("width"));
            m.height = value_or_nil(video.get("height"));
            m.frame_rate = parse_framerate(video.get("avg_frame_rate"));
            m.r_frame_rate = parse_framerate(video.get("r_frame_rate"));
            if m.frame_rate.is_none() {
                m.frame_rate = m.r_frame_rate;
            }
            if has_90_rotation(video.get("side_data_list")) {
                std::mem::swap(&mut m.width, &mut m.height);
            }
        }

        if let Some(audio) = streams.iter().find(|s| is_codec_type(s, "audio")) {
            m.audio_codec = value_or_nil(audio.get("codec_name"));
        }
    }

    if obj.contains_key("error") {
        m.invalid = true;
    }

    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn basic_video() {
        let m = parse_metadata(&json!({
            "format": {"duration": "12.340000", "bit_rate": "128000"},
            "streams": [
                {"codec_type": "video", "codec_name": "h264", "pix_fmt": "yuv420p",
                 "width": 1920, "height": 1080, "avg_frame_rate": "30/1", "r_frame_rate": "30/1"},
                {"codec_type": "audio", "codec_name": "aac"}
            ]
        }));
        assert_eq!(m.duration, Some(12.34));
        assert_eq!(m.bitrate, Some(128000));
        assert_eq!(m.video_codec, Some(json!("h264")));
        assert_eq!(m.audio_codec, Some(json!("aac")));
        assert_eq!(m.width, Some(json!(1920)));
        assert_eq!(m.frame_rate.unwrap().to_ruby_string(), "30/1");
        assert!(m.valid());
    }

    #[test]
    fn zero_avg_framerate_falls_back_to_r() {
        let m = parse_metadata(&json!({
            "streams": [{"codec_type": "video", "avg_frame_rate": "0/0", "r_frame_rate": "25/1"}]
        }));
        assert_eq!(m.frame_rate.unwrap().to_ruby_string(), "25/1");
        assert_eq!(m.r_frame_rate.unwrap().to_ruby_string(), "25/1");
    }

    #[test]
    fn rotation_swaps_dimensions() {
        let m = parse_metadata(&json!({
            "streams": [{"codec_type": "video", "width": 1920, "height": 1080,
                         "avg_frame_rate": "30/1", "r_frame_rate": "30/1",
                         "side_data_list": [{"rotation": -90}]}]
        }));
        assert_eq!(m.width, Some(json!(1080)));
        assert_eq!(m.height, Some(json!(1920)));
    }

    #[test]
    fn error_key_marks_invalid() {
        let m = parse_metadata(&json!({"error": {"code": -1}}));
        assert!(!m.valid());
    }

    #[tokio::test]
    async fn absent_ffprobe_has_the_dedicated_error() {
        let result = extract(
            std::path::Path::new("anything"),
            std::path::Path::new("/definitely/missing/ffprobe"),
        )
        .await;
        assert!(result.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn configured_ffprobe_output_is_parsed() {
        use std::os::unix::fs::PermissionsExt;

        let script = std::env::temp_dir().join(format!(
            "mastodon-video-metadata-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        std::fs::write(
            &script,
            "#!/bin/sh\nprintf '%s' '{\"format\":{\"duration\":\"2.5\",\"bit_rate\":\"42\"}}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let metadata = extract(std::path::Path::new("video"), &script)
            .await
            .unwrap();
        let _ = std::fs::remove_file(&script);
        assert!(metadata.valid());
        assert_eq!(metadata.duration, Some(2.5));
        assert_eq!(metadata.bitrate, Some(42));
    }
}
