use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::attachment::{Attachment, Error as AttachmentError, Options, Style};
use super::storage::Backend;
use indexmap::IndexMap;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("attachment interpolation failed: {0:?}")]
    Attachment(AttachmentError),
    #[error("processor failed: {0}")]
    Processor(String),
    #[error("invalid geometry: {0}")]
    Geometry(String),
    #[error(transparent)]
    Storage(#[from] super::storage::Error),
    /// `Stoplight::Error::RedLight`: object storage calls are switched off for now.
    #[error(transparent)]
    RedLight(crate::vendor::stoplight::RedLight),
}

impl From<AttachmentError> for Error {
    fn from(value: AttachmentError) -> Self {
        Self::Attachment(value)
    }
}

#[derive(Debug, Default)]
pub struct ProcessedUpload {
    pub files: IndexMap<String, PathBuf>,
    pub blurhash: Option<String>,
    pub colors: Option<super::color_extractor::Colors>,
    pub is_gifv: bool,
    pub correction: Option<super::type_corrector::Correction>,
    pub extracted_thumbnail: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Processor {
    LazyThumbnail,
    BlurhashTranscoder,
    TypeCorrector,
    Transcoder,
    GifTranscoder,
    ImageExtractor,
    ColorExtractor,
}

#[derive(Debug, Clone, Copy)]
pub struct Binaries<'a> {
    pub ffmpeg: &'a Path,
    pub ffprobe: &'a Path,
    pub vips: &'a Path,
}

pub fn style_order(attachment: &Attachment) -> Vec<String> {
    let mut order: Vec<String> = attachment
        .styles
        .keys()
        .filter(|name| *name == "original")
        .cloned()
        .collect();
    order.extend(
        attachment
            .styles
            .keys()
            .filter(|name| *name != "original")
            .cloned(),
    );
    order
}

pub async fn process_detached(
    attachment: &Attachment,
    input: &Path,
) -> Result<ProcessedUpload, Error> {
    let attachment = attachment.clone();
    let input = input.to_path_buf();
    crate::app::lib::request::detached(move || process(&attachment, &input)).await
}

pub async fn process_media_detached(
    attachment: &Attachment,
    input: &Path,
    plan: &MediaProcessing<'_>,
) -> Result<ProcessedUpload, Error> {
    let attachment = attachment.clone();
    let input = input.to_path_buf();
    let processors = plan.processors.to_vec();
    let ffmpeg = plan.binaries.ffmpeg.to_path_buf();
    let ffprobe = plan.binaries.ffprobe.to_path_buf();
    let vips = plan.binaries.vips.to_path_buf();
    let video_limit = plan.video_limit;
    let only_styles = plan.only_styles.clone();
    let skip_original = plan.skip_original;
    let processors_for = plan.processors_for;
    crate::app::lib::request::detached(move || {
        process_media(
            &attachment,
            &input,
            &MediaProcessing {
                processors: &processors,
                binaries: Binaries {
                    ffmpeg: &ffmpeg,
                    ffprobe: &ffprobe,
                    vips: &vips,
                },
                video_limit,
                only_styles,
                skip_original,
                processors_for,
            },
        )
    })
    .await
}

pub fn process(attachment: &Attachment, input: &Path) -> Result<ProcessedUpload, Error> {
    let directory = tempfile::tempdir()?.keep();
    let mut files = IndexMap::new();
    let mut blurhash = None;
    files.insert("original".to_owned(), input.to_path_buf());
    for name in style_order(attachment) {
        let style = &attachment.styles[&name];
        let source = files["original"].clone();
        let extension = style
            .format
            .as_deref()
            .or_else(|| source.extension().and_then(|value| value.to_str()))
            .unwrap_or("bin");
        let output = directory.join(format!("{name}.{extension}"));
        process_style(
            &source,
            &output,
            &name,
            style,
            attachment.local.unwrap_or(false),
        )?;
        if style.blurhash {
            blurhash = Some(encode_blurhash(&output)?);
        }
        files.insert(name, output);
    }
    Ok(ProcessedUpload {
        files,
        blurhash,
        ..ProcessedUpload::default()
    })
}

impl From<super::transcoder::Error> for Error {
    fn from(value: super::transcoder::Error) -> Self {
        match value {
            super::transcoder::Error::CommandNotFound => {
                Self::Processor("Could not run the `ffmpeg` command. Please install ffmpeg.".into())
            }
            super::transcoder::Error::Unsupported(message)
            | super::transcoder::Error::Failed(message) => Self::Processor(message),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaProcessing<'a> {
    pub processors: &'a [Processor],
    pub binaries: Binaries<'a>,
    pub video_limit: usize,
    pub only_styles: Option<Vec<String>>,
    pub skip_original: bool,
    /// The attachment's `processors:` lambda. Paperclip calls it again for every style, so once
    /// the original turns a GIF into an MP4 (`file_content_type = 'video/mp4'`), the styles after
    /// it get the video processors: the small style becomes a still frame before its blurhash.
    pub processors_for: Option<fn(Option<&str>) -> Vec<Processor>>,
}

impl<'a> MediaProcessing<'a> {
    pub fn processors_by(mut self, processors_for: fn(Option<&str>) -> Vec<Processor>) -> Self {
        self.processors_for = Some(processors_for);
        self
    }

    fn processes(&self, style_name: &str) -> bool {
        if style_name == "original" && self.skip_original {
            return false;
        }
        match &self.only_styles {
            None => true,
            Some(only) => only.iter().any(|name| name == style_name),
        }
    }
}

pub fn process_media(
    attachment: &Attachment,
    input: &Path,
    plan: &MediaProcessing<'_>,
) -> Result<ProcessedUpload, Error> {
    let binaries = plan.binaries;
    let video_limit = plan.video_limit;
    let directory = tempfile::tempdir()?.keep();
    let mut upload = ProcessedUpload::default();
    upload
        .files
        .insert("original".to_owned(), input.to_path_buf());

    let mut file_name = attachment.original_filename.clone();
    let mut content_type = attachment.content_type.clone();

    for name in style_order(attachment) {
        if !plan.processes(&name) {
            continue;
        }
        let style = &attachment.styles[&name];
        let name = name.as_str();
        let mut current = upload.files["original"].clone();
        let mut step = 0usize;
        let lambda_processors;
        let processors = match plan.processors_for {
            Some(processors_for) => {
                lambda_processors = processors_for(content_type.as_deref());
                lambda_processors.as_slice()
            }
            None => plan.processors,
        };

        for processor in processors {
            match processor {
                Processor::LazyThumbnail => {
                    let output = staged(&directory, name, step, style, &current);
                    process_style(
                        &current,
                        &output,
                        name,
                        style,
                        attachment.local.unwrap_or(false),
                    )?;
                    current = output;
                    step += 1;
                }
                Processor::Transcoder => {
                    let output = staged(&directory, name, step, style, &current);
                    let outcome = super::transcoder::make(
                        &current,
                        &output,
                        &transcoder_options(style),
                        binaries.ffmpeg,
                        binaries.ffprobe,
                        video_limit,
                    )?;
                    upload.is_gifv = upload.is_gifv || outcome.is_gifv;
                    current = output;
                    step += 1;
                }
                Processor::GifTranscoder => {
                    if !super::gif_transcoder::is_animated(&current) {
                        continue;
                    }
                    let output = staged(&directory, name, step, style, &current);
                    super::transcoder::make(
                        &current,
                        &output,
                        &transcoder_options(style),
                        binaries.ffmpeg,
                        binaries.ffprobe,
                        video_limit,
                    )?;
                    if name == "original" {
                        upload.is_gifv = true;
                        if let Some(previous) = file_name.as_deref() {
                            let corrected = format!("{}.mp4", stem(previous));
                            file_name = Some(corrected.clone());
                            content_type = Some("video/mp4".to_owned());
                            upload.correction = Some(super::type_corrector::Correction {
                                file_name: corrected,
                                content_type: "video/mp4".to_owned(),
                            });
                        }
                    }
                    current = output;
                    step += 1;
                }
                Processor::BlurhashTranscoder => {
                    if name == "small" || style.blurhash {
                        upload.blurhash = Some(encode_blurhash(&current)?);
                    }
                }
                Processor::ColorExtractor => {
                    if let Ok(Some(colors)) =
                        super::color_extractor::extract_colors_from_file(&current, binaries.vips)
                    {
                        upload.colors = Some(colors);
                    }
                }
                Processor::ImageExtractor => {
                    if name != "original" {
                        continue;
                    }
                    let output = directory.join("extracted_thumbnail.png");
                    match super::image_extractor::extract(&current, &output, binaries.ffmpeg) {
                        Ok(true) => upload.extracted_thumbnail = Some(output),
                        Ok(false) => {}
                        Err(_) => {
                            return Err(Error::Processor(
                                "Could not run the `ffmpeg` command. Please install ffmpeg.".into(),
                            ));
                        }
                    }
                }
                Processor::TypeCorrector => {
                    let (Some(current_name), Some(current_type)) =
                        (file_name.clone(), content_type.clone())
                    else {
                        continue;
                    };
                    if let Some(correction) =
                        super::type_corrector::correct(&current_name, &current_type, name, style)
                    {
                        file_name = Some(correction.file_name.clone());
                        content_type = Some(correction.content_type.clone());
                        upload.correction = Some(correction);
                    }
                }
            }
        }

        upload.files.insert(name.to_owned(), current);
    }

    Ok(upload)
}

fn transcoder_options(style: &Style) -> super::transcoder::Options {
    super::transcoder::Options {
        format: style.format.clone(),
        time: style.time,
        passthrough: style.passthrough.clone(),
        convert_options: style.convert_options.clone(),
        vfr_frame_rate_threshold: style.vfr_frame_rate_threshold,
    }
}

fn staged(directory: &Path, style_name: &str, step: usize, style: &Style, input: &Path) -> PathBuf {
    let extension = style
        .format
        .as_deref()
        .or_else(|| input.extension().and_then(|value| value.to_str()))
        .unwrap_or("bin");
    directory.join(format!("{style_name}-{step}.{extension}"))
}

fn stem(file_name: &str) -> String {
    let base = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .to_owned();
    match base.rfind('.') {
        Some(index) if index > 0 => base[..index].to_owned(),
        _ => base,
    }
}

fn needs_different_geometry(dimensions: Option<(u64, u64)>, style: &Style) -> bool {
    let Some((current_width, current_height)) = dimensions else {
        return true;
    };
    if let Some(pixels) = style.pixels {
        return current_width.saturating_mul(current_height) > pixels;
    }
    match target_geometry(dimensions, style) {
        Ok(Some((width, height, _))) => current_width != width && current_height != height,
        _ => false,
    }
}

fn needs_convert(dimensions: Option<(u64, u64)>, style: &Style, local: bool) -> bool {
    let different_geometry = (style.geometry.is_some() || style.pixels.is_some())
        && needs_different_geometry(dimensions, style);
    different_geometry || style.format.is_some() || style.static_image || local
}

fn process_style(
    input: &Path,
    output: &Path,
    name: &str,
    style: &Style,
    local: bool,
) -> Result<(), Error> {
    // Read once: every geometry decision below uses it.
    let dimensions = image_dimensions(input);
    if !needs_convert(dimensions, style, local) {
        fs::copy(input, output)?;
        return Ok(());
    }
    let geometry = target_geometry(dimensions, style)?;
    if geometry.is_none() {
        let input_extension = input.extension().and_then(|value| value.to_str());
        let needs_conversion = style.static_image
            || style
                .format
                .as_deref()
                .is_some_and(|format| Some(format) != input_extension);
        if !needs_conversion {
            fs::copy(input, output)?;
            return Ok(());
        }
        blocked_loader(input, name)?;
        let mut command = Command::new("vips");
        command
            .arg("copy")
            .arg(input)
            .arg(save_target(output, style));
        return run(command, &format!("vips style {name}"));
    }
    let (width, height, crop) = geometry.expect("checked above");
    let input_is_gif = input
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("gif"));
    let output_is_gif =
        style.format.as_deref() == Some("gif") || (style.format.is_none() && input_is_gif);
    if output_is_gif && !style.static_image {
        return animated_gif(input, output, width, height, crop);
    }

    blocked_loader(input, name)?;
    let mut command = Command::new("vips");
    command
        .arg("thumbnail")
        .arg(input)
        .arg(save_target(output, style))
        .arg(width.to_string())
        .arg("--height")
        .arg(height.to_string())
        .arg("--size")
        .arg("down");
    if crop {
        command.arg("--crop").arg("centre");
    }
    run(command, &format!("vips style {name}"))
}

/// The output with upstream's save options: every field but `icc-profile-data` removed, which
/// `vips` would otherwise carry over (GPS position, camera serial, XMP), and `Q: 90, interlace`
/// for JPEG. The CLI takes them in the file name.
fn save_target(output: &Path, style: &Style) -> std::ffi::OsString {
    let mut options = vec![metadata_option()];
    if style.format.as_deref() == Some("jpg") {
        options.extend(["Q=90", "interlace"]);
    }
    let mut target = output.as_os_str().to_owned();
    target.push(format!("[{}]", options.join(",")));
    target
}

/// `keep=icc`; libvips before 8.15 has only `strip`, which drops the colour profile too.
fn metadata_option() -> &'static str {
    static OPTION: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    OPTION.get_or_init(|| {
        let version = Command::new("vips")
            .arg("--version")
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        let mut numbers = version
            .trim()
            .trim_start_matches("vips-")
            .split('.')
            .map(|part| part.parse::<u32>().unwrap_or(0));
        match (numbers.next(), numbers.next()) {
            (Some(major), Some(minor)) if (major, minor) >= (8, 15) => "keep=icc",
            _ => "strip",
        }
    })
}

fn target_geometry(
    dimensions: Option<(u64, u64)>,
    style: &Style,
) -> Result<Option<(u64, u64, bool)>, Error> {
    if let Some(pixels) = style.pixels {
        let Some((width, height)) = dimensions else {
            return Ok(None);
        };
        let ratio = width as f64 / height as f64;
        return Ok(Some((
            (pixels as f64 * ratio).sqrt().round() as u64,
            (pixels as f64 / ratio).sqrt().round() as u64,
            false,
        )));
    }
    let Some(raw) = style.geometry.as_deref() else {
        return Ok(None);
    };
    let crop = raw.ends_with('#');
    let geometry = raw.trim_end_matches(['#', '>']);
    let (width, height) = geometry
        .split_once('x')
        .ok_or_else(|| Error::Geometry(raw.to_owned()))?;
    let width: u64 = width.parse().map_err(|_| Error::Geometry(raw.to_owned()))?;
    let height: u64 = height
        .parse()
        .map_err(|_| Error::Geometry(raw.to_owned()))?;

    if width == height {
        if let Some((current_width, current_height)) = dimensions {
            let min_side = current_width.min(current_height);
            if min_side < width {
                return Ok(Some((min_side, min_side, crop)));
            }
        }
    }

    Ok(Some((width, height, crop)))
}

fn animated_gif(
    input: &Path,
    output: &Path,
    width: u64,
    height: u64,
    crop: bool,
) -> Result<(), Error> {
    let sizing = if crop {
        format!(
            "scale={width}:{height}:force_original_aspect_ratio=increase,\
             crop='min(iw,ih)':'min(iw,ih)'"
        )
    } else {
        format!("scale={width}:{height}:force_original_aspect_ratio=decrease")
    };
    let filter = format!(
        "{sizing},split[a][b];[a]palettegen=max_colors=32[p];\
         [b][p]paletteuse=dither=bayer"
    );
    let mut command = Command::new("ffmpeg");
    command
        .arg("-nostdin")
        .arg("-i")
        .arg(input)
        .arg("-map_metadata")
        .arg("-1")
        .arg("-fpsmax")
        .arg("60")
        .arg("-frames:v")
        .arg("3000")
        .arg("-filter_complex")
        .arg(filter)
        .arg("-y")
        .arg(output);
    run(command, "ffmpeg animated GIF")
}

const HEIF_BRANDS: [&[u8; 8]; 13] = [
    b"ftypheic",
    b"ftypheix",
    b"ftyphevc",
    b"ftypheim",
    b"ftypheis",
    b"ftyphevm",
    b"ftyphevs",
    b"ftypmif1",
    b"ftypmif2",
    b"ftypmif3",
    b"ftypmsf1",
    b"ftypavif",
    b"ftypavis",
];

fn blocked_loader(input: &Path, name: &str) -> Result<(), Error> {
    let mut head = [0_u8; 12];
    let heif = fs::File::open(input)
        .and_then(|mut file| io::Read::read_exact(&mut file, &mut head))
        .is_ok()
        && {
            let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
            length <= 2048
                && length % 4 == 0
                && HEIF_BRANDS.iter().any(|brand| head[4..] == brand[..])
        };
    if heif {
        return Err(Error::Processor(format!(
            "vips style {name}: VipsForeignLoadHeif: operation is blocked"
        )));
    }
    Ok(())
}

fn run(mut command: Command, label: &str) -> Result<(), Error> {
    let output = command.output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::Processor(format!(
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

pub fn image_dimensions(path: &Path) -> Option<(u64, u64)> {
    let bytes = fs::read(path).ok()?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((
            u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?) as u64,
            u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?) as u64,
        ));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some((
            u16::from_le_bytes(bytes.get(6..8)?.try_into().ok()?) as u64,
            u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?) as u64,
        ));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return webp_dimensions(&bytes);
    }
    if bytes.starts_with(b"\xff\xd8") {
        return jpeg_dimensions(&bytes);
    }
    vips_dimensions(path)
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u64, u64)> {
    match bytes.get(12..16)? {
        b"VP8 " => {
            let start = bytes
                .windows(3)
                .position(|window| window == b"\x9d\x01\x2a")?
                + 3;
            Some((
                (u16::from_le_bytes(bytes.get(start..start + 2)?.try_into().ok()?) & 0x3fff) as u64,
                (u16::from_le_bytes(bytes.get(start + 2..start + 4)?.try_into().ok()?) & 0x3fff)
                    as u64,
            ))
        }
        b"VP8L" => {
            if bytes.get(20) != Some(&0x2f) {
                return None;
            }
            let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
            Some((
                (bits & 0x3fff) as u64 + 1,
                ((bits >> 14) & 0x3fff) as u64 + 1,
            ))
        }
        b"VP8X" => {
            let dimensions = bytes.get(24..30)?;
            let width = u32::from_le_bytes([dimensions[0], dimensions[1], dimensions[2], 0]) + 1;
            let height = u32::from_le_bytes([dimensions[3], dimensions[4], dimensions[5], 0]) + 1;
            Some((width as u64, height as u64))
        }
        _ => None,
    }
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u64, u64)> {
    let mut index = 2usize;
    while index + 3 < bytes.len() {
        if bytes[index] != 0xff {
            index += 1;
            continue;
        }
        while bytes.get(index) == Some(&0xff) {
            index += 1;
        }
        let marker = *bytes.get(index)?;
        index += 1;
        if marker == 0xd8 || marker == 0xd9 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = u16::from_be_bytes(bytes.get(index..index + 2)?.try_into().ok()?) as usize;
        if length < 2 {
            return None;
        }
        if matches!(
            marker,
            0xc0 | 0xc1
                | 0xc2
                | 0xc3
                | 0xc5
                | 0xc6
                | 0xc7
                | 0xc9
                | 0xca
                | 0xcb
                | 0xcd
                | 0xce
                | 0xcf
        ) {
            return Some((
                u16::from_be_bytes(bytes.get(index + 5..index + 7)?.try_into().ok()?) as u64,
                u16::from_be_bytes(bytes.get(index + 3..index + 5)?.try_into().ok()?) as u64,
            ));
        }
        index = index.checked_add(length)?;
    }
    None
}

/// `vipsheader`'s summary line, `path: WIDTHxHEIGHT ...`, read for both sides at once.
fn vips_dimensions(path: &Path) -> Option<(u64, u64)> {
    let output = Command::new("vipsheader").arg(path).output().ok()?;
    output.status.success().then_some(())?;
    let summary = String::from_utf8_lossy(&output.stdout);
    let size = summary.rsplit_once(": ")?.1.split_whitespace().next()?;
    let (width, height) = size.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// `MediaAttachment::BLURHASH_OPTIONS`: `x_comp: 4, y_comp: 4`.
const BLURHASH_X_COMPONENTS: usize = 4;
const BLURHASH_Y_COMPONENTS: usize = 4;

pub fn encode_blurhash(path: &Path) -> Result<String, Error> {
    let (x_components, y_components) = (BLURHASH_X_COMPONENTS, BLURHASH_Y_COMPONENTS);
    let directory = tempfile::tempdir()?;
    let ppm = directory.path().join("blurhash.ppm");
    let mut command = Command::new("vips");
    command
        .arg("thumbnail")
        .arg(path)
        .arg(&ppm)
        .arg("100")
        .arg("--size")
        .arg("down");
    run(command, "vips blurhash thumbnail")?;
    let (width, height, pixels) = read_ppm(&fs::read(ppm)?)?;

    let mut factors = Vec::with_capacity(x_components * y_components);
    for y in 0..y_components {
        for x in 0..x_components {
            let normalisation = if x == 0 && y == 0 { 1.0 } else { 2.0 };
            let mut colour = [0.0f64; 3];
            for py in 0..height {
                for px in 0..width {
                    let basis = normalisation
                        * (std::f64::consts::PI * x as f64 * px as f64 / width as f64).cos()
                        * (std::f64::consts::PI * y as f64 * py as f64 / height as f64).cos();
                    let offset = (py * width + px) * 3;
                    for channel in 0..3 {
                        colour[channel] += basis * srgb_to_linear(pixels[offset + channel]);
                    }
                }
            }
            let scale = (width * height) as f64;
            factors.push(colour.map(|value| value / scale));
        }
    }

    let mut result = base83((x_components - 1 + (y_components - 1) * 9) as u32, 1);
    let maximum = factors
        .iter()
        .skip(1)
        .flat_map(|factor| factor.iter())
        .fold(0.0f64, |maximum, value| maximum.max(value.abs()));
    let quantised = (maximum * 166.0 - 0.5).floor().clamp(0.0, 82.0) as u32;
    result.push_str(&base83(quantised, 1));
    let actual_maximum = (quantised + 1) as f64 / 166.0;
    result.push_str(&base83(encode_dc(factors[0]), 4));
    for factor in factors.into_iter().skip(1) {
        let quantise = |value: f64| {
            (sign_pow(value / actual_maximum, 0.5) * 9.0 + 9.5)
                .floor()
                .clamp(0.0, 18.0) as u32
        };
        result.push_str(&base83(
            quantise(factor[0]) * 19 * 19 + quantise(factor[1]) * 19 + quantise(factor[2]),
            2,
        ));
    }
    Ok(result)
}

fn read_ppm(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), Error> {
    if !bytes.starts_with(b"P6") {
        return Err(Error::Processor("VIPS did not produce binary PPM".into()));
    }
    let mut index = 2;
    let mut tokens = Vec::new();
    while tokens.len() < 3 {
        while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
            index += 1;
        }
        if bytes.get(index) == Some(&b'#') {
            while bytes.get(index).is_some_and(|byte| *byte != b'\n') {
                index += 1;
            }
            continue;
        }
        let start = index;
        while bytes
            .get(index)
            .is_some_and(|byte| !byte.is_ascii_whitespace())
        {
            index += 1;
        }
        tokens.push(
            std::str::from_utf8(&bytes[start..index])
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .ok_or_else(|| Error::Processor("invalid PPM header".into()))?,
        );
    }
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    let (width, height, maximum) = (tokens[0], tokens[1], tokens[2]);
    if maximum != 255 || bytes.len().saturating_sub(index) != width * height * 3 {
        return Err(Error::Processor("invalid PPM pixel data".into()));
    }
    Ok((width, height, bytes[index..].to_vec()))
}

fn srgb_to_linear(value: u8) -> f64 {
    let value = value as f64 / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f64) -> u32 {
    let value = value.clamp(0.0, 1.0);
    let converted = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (converted * 255.0 + 0.5).floor() as u32
}

fn encode_dc(colour: [f64; 3]) -> u32 {
    (linear_to_srgb(colour[0]) << 16) + (linear_to_srgb(colour[1]) << 8) + linear_to_srgb(colour[2])
}

fn sign_pow(value: f64, exponent: f64) -> f64 {
    value.abs().powf(exponent).copysign(value)
}

fn base83(mut value: u32, length: usize) -> String {
    const CHARACTERS: &[u8] =
        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz#$%*+,-.:;=?@[]^_{|}~";
    let mut output = String::with_capacity(length);
    for index in 1..=length {
        let divisor = 83u32.pow((length - index) as u32);
        output.push(CHARACTERS[((value / divisor) % 83) as usize] as char);
        value %= divisor.max(1);
    }
    output
}

pub async fn save(
    attachment: &Attachment,
    options: &Options,
    upload: &ProcessedUpload,
    store: &Backend,
) -> Result<(), Error> {
    let mut writes = Vec::new();
    for (style, path) in &upload.files {
        if let Some(key) = attachment.path(options, Some(style))? {
            writes.push((key, path));
        }
    }
    let content_type = attachment.content_type.as_deref();
    behind_stoplight(store, !writes.is_empty(), || async {
        for (key, path) in &writes {
            store.put_file(key, path, content_type).await?;
        }
        Ok(())
    })
    .await
}

pub async fn read(
    attachment: &Attachment,
    options: &Options,
    style_name: Option<&str>,
    store: &Backend,
) -> Result<Option<Vec<u8>>, Error> {
    let Some(key) = attachment.path(options, style_name)? else {
        return Ok(None);
    };
    Ok(store.read(&key).await?)
}

pub async fn destroy(
    attachment: &Attachment,
    options: &Options,
    store: &Backend,
) -> Result<(), Error> {
    let mut styles = vec!["original".to_owned()];
    styles.extend(attachment.styles.keys().cloned());
    let mut deletes = Vec::new();
    for style in styles {
        if let Some(key) = attachment.path(options, Some(&style))? {
            deletes.push(key);
        }
    }
    behind_stoplight(store, !deletes.is_empty(), || async {
        for key in &deletes {
            store.delete(key).await?;
        }
        Ok(())
    })
    .await
}

/// `Paperclip::AttachmentExtensions#save`: writes and deletes run behind the
/// `storage:object` light, so an object storage outage fails fast instead of stalling
/// every upload. With nothing queued, the storage is not touched and the light is skipped.
async fn behind_stoplight<F, Fut>(store: &Backend, queued: bool, perform: F) -> Result<(), Error>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), Error>>,
{
    use crate::config::stoplight;
    use crate::vendor::stoplight::{Failure, RunOutcome};

    if !queued {
        return perform().await;
    }
    let Some(mut redis) = stoplight::data_store().await else {
        return perform().await;
    };
    let light = stoplight::storage_object();
    let now = chrono::Utc::now();
    let mut pending = Some(perform);
    let mut performed = None;
    let (pending_slot, performed_slot) = (&mut pending, &mut performed);
    let outcome = light
        .run(&mut redis, now, move || async move {
            let Some(perform) = pending_slot.take() else {
                return Ok(());
            };
            let result = perform().await;
            let failure = result.as_ref().err().map(|error| {
                Failure::from_error(error_class(store, error), &error.to_string(), now)
            });
            *performed_slot = Some(result);
            failure.map_or(Ok(()), Err)
        })
        .await;
    if let Ok((RunOutcome::Blocked(red_light), _)) = outcome {
        return Err(Error::RedLight(red_light));
    }
    match (performed, pending) {
        (Some(result), _) => result,
        // Redis failed before the light let the call through: the fail-safe data store
        // lets it run.
        (None, Some(perform)) => perform().await,
        (None, None) => Ok(()),
    }
}

/// The class Ruby's storage client raises for `error`. The AWS SDK wraps transport
/// failures (`SocketError`, `IOError`, `OpenSSL::SSL::SSLError`, refused connections)
/// in `Seahorse::Client::NetworkingError`; fog and Azure raise their own classes.
fn error_class(store: &Backend, error: &Error) -> &'static str {
    use super::storage::{http, Error as StorageError};

    match (store, error) {
        (
            Backend::S3(_),
            Error::Storage(
                StorageError::Networking(_)
                | StorageError::Http(
                    http::Error::NoAddress(_)
                    | http::Error::Connect(_)
                    | http::Error::Tls(_)
                    | http::Error::Io(_),
                ),
            ),
        ) => crate::config::stoplight::NETWORKING_ERROR,
        _ => "StandardError",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_filesystem_backend_satisfies_the_object_store_contract() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("a/b.bin");
        let key = path.to_str().unwrap();
        let store = Backend::Filesystem;
        store
            .put(key, b"first".to_vec(), Some("x/test"))
            .await
            .unwrap();
        store
            .put(key, b"second".to_vec(), Some("x/test"))
            .await
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");

        let copy = directory.path().join("copy.bin");
        assert!(store.copy_to_local_file(key, &copy).await.unwrap());
        assert_eq!(fs::read(&copy).unwrap(), b"second");
        assert_eq!(
            store.read(key).await.unwrap().as_deref(),
            Some(&b"second"[..])
        );

        store.delete(key).await.unwrap();
        store.delete(key).await.unwrap();
        assert!(!store.copy_to_local_file(key, &copy).await.unwrap());
        assert_eq!(store.read(key).await.unwrap(), None);
    }

    #[test]
    fn vips_reads_dimensions_from_the_live_decoder() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.svg");
        fs::write(
            &path,
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="13" height="7"/>"#,
        )
        .unwrap();
        assert_eq!(image_dimensions(&path), Some((13, 7)));
    }

    #[test]
    fn truncated_headers_match_fast_image() {
        let fixtures = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .join("crates/server/tests/fixtures/files");
        for (name, length, expected) in [
            ("600x400.png", 32, (600, 400)),
            ("attachment.gif", 16, (600, 400)),
            ("600x400.webp", 32, (600, 400)),
            ("600x400.jpeg", 256, (600, 400)),
        ] {
            let bytes = fs::read(fixtures.join(name)).unwrap();
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join(name);
            fs::write(&path, &bytes[..length.min(bytes.len())]).unwrap();
            assert_eq!(image_dimensions(&path), Some(expected), "{name}");
        }
    }

    #[test]
    fn blurhash_matches_the_upstream_gem() {
        let path = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .join("crates/server/tests/fixtures/files/attachment.jpg");
        assert_eq!(
            encode_blurhash(&path).unwrap(),
            "UDKw:zyZ.9xs?KKQocn#0;-;%1i^Rk-.IVIU"
        );
    }

    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&[0, 0, 0, 13]);
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes
    }

    fn sized_png(width: u32, height: u32) -> (tempfile::TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        fs::write(&path, png_header(width, height)).unwrap();
        (directory, path)
    }

    fn square_style() -> Style {
        Style {
            geometry: Some("400x400#".to_owned()),
            ..Style::default()
        }
    }

    #[test]
    fn a_square_target_shrinks_to_the_shorter_side_rather_than_enlarging() {
        let (_dir, path) = sized_png(300, 200);
        assert_eq!(
            target_geometry(image_dimensions(&path), &square_style()).unwrap(),
            Some((200, 200, true))
        );
    }

    #[test]
    fn a_square_target_is_kept_when_the_source_is_large_enough() {
        let (_dir, path) = sized_png(1000, 800);
        assert_eq!(
            target_geometry(image_dimensions(&path), &square_style()).unwrap(),
            Some((400, 400, true))
        );
    }

    #[test]
    fn a_non_square_target_is_never_shrunk() {
        let (_dir, path) = sized_png(100, 100);
        let style = Style {
            geometry: Some("1200x630#".to_owned()),
            ..square_style()
        };
        assert_eq!(
            target_geometry(image_dimensions(&path), &style).unwrap(),
            Some((1200, 630, true))
        );
    }

    #[test]
    fn a_remote_attachment_that_already_matches_is_copied_verbatim() {
        let (_dir, path) = sized_png(400, 400);
        assert!(!needs_convert(
            image_dimensions(&path),
            &square_style(),
            false
        ));
        assert!(needs_convert(
            image_dimensions(&path),
            &square_style(),
            true
        ));
    }

    #[test]
    fn a_declared_format_or_static_flag_always_converts() {
        let (_dir, path) = sized_png(400, 400);
        let formatted = Style {
            format: Some("jpg".to_owned()),
            ..square_style()
        };
        assert!(needs_convert(image_dimensions(&path), &formatted, false));
        let static_image = Style {
            static_image: true,
            ..square_style()
        };
        assert!(needs_convert(image_dimensions(&path), &static_image, false));
    }

    /// A JPEG with a colour profile and an EXIF `Artist`, as a camera would write.
    fn jpeg_with_exif(directory: &Path) -> PathBuf {
        let plain = directory.join("plain.v");
        let profiled = directory.join("profiled.jpg");
        let made = Command::new("vips")
            .args(["black", plain.to_str().unwrap(), "64", "48", "--bands", "3"])
            .status()
            .unwrap()
            .success()
            && Command::new("vips")
                .args([
                    "icc_transform",
                    plain.to_str().unwrap(),
                    profiled.to_str().unwrap(),
                ])
                .args(["srgb", "--input-profile", "srgb"])
                .status()
                .unwrap()
                .success();
        assert!(made);
        let artist = b"SecretArtist\0";
        let mut tiff = b"MM\0*\0\0\0\x08\0\x01\x01\x3b\0\x02".to_vec();
        tiff.extend_from_slice(&(artist.len() as u32).to_be_bytes());
        tiff.extend_from_slice(&26u32.to_be_bytes());
        tiff.extend_from_slice(&[0; 4]);
        tiff.extend_from_slice(artist);
        let mut segment = b"Exif\0\0".to_vec();
        segment.extend_from_slice(&tiff);
        let jpeg = fs::read(&profiled).unwrap();
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&((segment.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&segment);
        out.extend_from_slice(&jpeg[2..]);
        let path = directory.join("camera.jpg");
        fs::write(&path, out).unwrap();
        path
    }

    fn header_field(path: &Path, field: &str) -> Option<String> {
        let output = Command::new("vipsheader")
            .args(["-f", field])
            .arg(path)
            .output()
            .unwrap();
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    #[test]
    fn processed_images_keep_only_the_colour_profile() {
        let directory = tempfile::tempdir().unwrap();
        let input = jpeg_with_exif(directory.path());
        assert!(header_field(&input, "exif-ifd0-Artist").is_some());
        let resized = Style {
            pixels: Some(1_000),
            format: Some("jpg".to_owned()),
            ..Style::default()
        };
        let converted = Style {
            format: Some("png".to_owned()),
            static_image: true,
            ..Style::default()
        };
        for (style, file) in [(resized, "resized.jpg"), (converted, "converted.png")] {
            let output = directory.path().join(file);
            process_style(&input, &output, "test", &style, true).unwrap();
            assert_eq!(header_field(&output, "exif-data"), None, "{file}");
            assert!(!fs::read(&output)
                .unwrap()
                .windows(12)
                .any(|window| window == b"SecretArtist"));
            if metadata_option() == "keep=icc" {
                assert!(
                    header_field(&output, "icc-profile-data").is_some(),
                    "{file}"
                );
            }
        }
        let resized = directory.path().join("resized.jpg");
        assert_eq!(header_field(&resized, "interlaced").as_deref(), Some("1"));
    }

    #[test]
    fn a_pixel_budget_only_converts_when_the_source_exceeds_it() {
        let (_dir, path) = sized_png(100, 100);
        let under = Style {
            geometry: None,
            pixels: Some(40_000),
            ..square_style()
        };
        assert!(!needs_convert(image_dimensions(&path), &under, false));
        let over = Style {
            geometry: None,
            pixels: Some(9_000),
            ..square_style()
        };
        assert!(needs_convert(image_dimensions(&path), &over, false));
    }
}
