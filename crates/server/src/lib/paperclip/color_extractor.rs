use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Rgb {
    pub fn new(r: f64, g: f64, b: f64) -> Self {
        Rgb { r, g, b }
    }
}

const MIN_CONTRAST: f64 = 3.0;
const ACCENT_MIN_CONTRAST: f64 = 2.0;
const BINS: i64 = 10;

fn fpow(base: f64, exp: f64) -> f64 {
    base.powf(exp)
}

struct Lab {
    l: f64,
    a: f64,
    b: f64,
}

fn normalize_rgb_component(c: f64) -> f64 {
    let c = c / 255.0;
    let c = if c > 0.04045 {
        fpow((c + 0.055) / 1.055, 2.4)
    } else {
        c / 12.92
    };
    c * 100.0
}

fn rgb_to_xyz(rgb: &Rgb) -> (f64, f64, f64) {
    let r = normalize_rgb_component(rgb.r);
    let g = normalize_rgb_component(rgb.g);
    let b = normalize_rgb_component(rgb.b);
    (
        r * 0.4124 + g * 0.3576 + b * 0.1805,
        r * 0.2126 + g * 0.7152 + b * 0.0722,
        r * 0.0193 + g * 0.1192 + b * 0.9505,
    )
}

fn normalize_xyz_component(c: f64) -> f64 {
    if c > 0.008856 {
        fpow(c, 1.0 / 3.0)
    } else {
        (c * 7.787) + (16.0 / 116.0)
    }
}

fn xyz_to_lab(x: f64, y: f64, z: f64) -> Lab {
    let x = normalize_xyz_component(x / 95.047);
    let y = normalize_xyz_component(y / 100.000);
    let z = normalize_xyz_component(z / 108.883);
    Lab {
        l: (116.0 * y) - 16.0,
        a: 500.0 * (x - y),
        b: 200.0 * (y - z),
    }
}

fn radians(n: f64) -> f64 {
    std::f64::consts::PI / 180.0 * n
}

fn degrees(n: f64) -> f64 {
    180.0 / std::f64::consts::PI * n
}

fn hp_f(x: f64, y: f64) -> f64 {
    let tmphp = degrees(x.atan2(y));
    if tmphp >= 0.0 {
        tmphp
    } else {
        tmphp + 360.0
    }
}

fn dhp_f(c1: f64, c2: f64, h1p: f64, h2p: f64) -> f64 {
    let diff = h2p - h1p;
    if c1 * c2 == 0.0 {
        0.0
    } else if diff.abs() <= 180.0 {
        diff
    } else if diff > 180.0 {
        diff - 360.0
    } else {
        diff + 360.0
    }
}

fn a_hp_f(c1: f64, c2: f64, h1p: f64, h2p: f64) -> f64 {
    let sum = h1p + h2p;
    let diff = h1p - h2p;
    if c1 * c2 == 0.0 {
        sum
    } else if diff.abs() <= 180.0 {
        sum / 2.0
    } else if sum < 360.0 {
        (sum + 360.0) / 2.0
    } else {
        (sum - 360.0) / 2.0
    }
}

fn ciede2000(c1: &Lab, c2: &Lab) -> f64 {
    let (l1, a1, b1) = (c1.l, c1.a, c1.b);
    let (l2, a2, b2) = (c2.l, c2.a, c2.b);
    let (kl, kc, kh) = (1.0, 1.0, 1.0);

    let c1 = (fpow(a1, 2.0) + fpow(b1, 2.0)).sqrt();
    let c2 = (fpow(a2, 2.0) + fpow(b2, 2.0)).sqrt();

    let a_c1_c2 = (c1 + c2) / 2.0;
    let g = 0.5 * (1.0 - (fpow(a_c1_c2, 7.0) / (fpow(a_c1_c2, 7.0) + fpow(25.0, 7.0))).sqrt());

    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = (fpow(a1p, 2.0) + fpow(b1, 2.0)).sqrt();
    let c2p = (fpow(a2p, 2.0) + fpow(b2, 2.0)).sqrt();
    let h1p = hp_f(b1, a1p);
    let h2p = hp_f(b2, a2p);

    let dlp = l2 - l1;
    let dcp = c2p - c1p;
    let dhp_tmp = dhp_f(c1, c2, h1p, h2p);
    let dhp = 2.0 * (c1p * c2p).sqrt() * (radians(dhp_tmp) / 2.0).sin();

    let a_l = (l1 + l2) / 2.0;
    let a_cp = (c1p + c2p) / 2.0;
    let a_hp = a_hp_f(c1, c2, h1p, h2p);
    let t = 1.0 - 0.17 * radians(a_hp - 30.0).cos()
        + 0.24 * radians(2.0 * a_hp).cos()
        + 0.32 * radians(3.0 * a_hp + 6.0).cos()
        - 0.20 * radians(4.0 * a_hp - 63.0).cos();
    let d_ro = 30.0 * (-fpow((a_hp - 275.0) / 25.0, 2.0)).exp();
    let rc = (fpow(a_cp, 7.0) / (fpow(a_cp, 7.0) + fpow(25.0, 7.0))).sqrt();
    let sl = 1.0 + ((0.015 * fpow(a_l - 50.0, 2.0)) / (20.0 + fpow(a_l - 50.0, 2.0)).sqrt());
    let sc = 1.0 + 0.045 * a_cp;
    let sh = 1.0 + 0.015 * a_cp * t;
    let rt = -2.0 * rc * radians(2.0 * d_ro).sin();

    (fpow(dlp / (sl * kl), 2.0)
        + fpow(dcp / (sc * kc), 2.0)
        + fpow(dhp / (sh * kh), 2.0)
        + rt * (dcp / (sc * kc)) * (dhp / (sh * kh)))
        .sqrt()
}

pub fn color_diff_between(c1: &Rgb, c2: &Rgb) -> f64 {
    let (x1, y1, z1) = rgb_to_xyz(c1);
    let (x2, y2, z2) = rgb_to_xyz(c2);
    ciede2000(&xyz_to_lab(x1, y1, z1), &xyz_to_lab(x2, y2, z2))
}

pub fn w3c_contrast(color1: &Rgb, color2: &Rgb) -> f64 {
    let luminance1 = (rgb_to_xyz(color1).1 * 0.01) + 0.05;
    let luminance2 = (rgb_to_xyz(color2).1 * 0.01) + 0.05;
    if luminance1 > luminance2 {
        luminance1 / luminance2
    } else {
        luminance2 / luminance1
    }
}

fn ruby_round(v: f64) -> i64 {
    v.round() as i64
}

pub fn rgb_to_hsl(r: f64, g: f64, b: f64) -> [i64; 3] {
    let r = r / 255.0;
    let g = g / 255.0;
    let b = b / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let mut h;
    let s;

    if max == min {
        h = 0.0;
        s = 0.0;
    } else {
        let d = max - min;
        s = if l >= 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };

        h = if max == r {
            ((g - b) / d) + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            ((b - r) / d) + 2.0
        } else {
            ((r - g) / d) + 4.0
        };

        h /= 6.0;
    }

    [
        ruby_round(h * 360.0),
        ruby_round(s * 100.0),
        ruby_round(l * 100.0),
    ]
}

fn hue_to_rgb(p: f64, q: f64, mut t: f64) -> f64 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + ((q - p) * 6.0 * t);
    }
    if t < 1.0 / 2.0 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + ((q - p) * ((2.0 / 3.0) - t) * 6.0);
    }
    p
}

pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [i64; 3] {
    let h = h / 360.0;
    let s = s / 100.0;
    let l = l / 100.0;

    let (r, g, b);
    if s == 0.0 {
        r = l;
        g = l;
        b = l;
    } else {
        let q = if l < 0.5 {
            l * (s + 1.0)
        } else {
            l + s - (l * s)
        };
        let p = (2.0 * l) - q;
        r = hue_to_rgb(p, q, h + (1.0 / 3.0));
        g = hue_to_rgb(p, q, h);
        b = hue_to_rgb(p, q, h - (1.0 / 3.0));
    }

    [
        ruby_round(r * 255.0),
        ruby_round(g * 255.0),
        ruby_round(b * 255.0),
    ]
}

fn lighten_or_darken(color: &Rgb, by: i64) -> Rgb {
    let [hue, saturation, light] = rgb_to_hsl(color.r, color.g, color.b);
    let light = if light < 50 {
        100.min(light + by)
    } else {
        0.max(light - by)
    };
    let [r, g, b] = hsl_to_rgb(hue as f64, saturation as f64, light as f64);
    Rgb::new(r as f64, g as f64, b as f64)
}

pub fn rgb_from_hist_xy(x: i64, y: i64) -> Rgb {
    let r = ((x / BINS) as f64 + 0.5) * 256.0 / BINS as f64;
    let g = (y as f64 + 0.5) * 256.0 / BINS as f64;
    let b = ((x % BINS) as f64 + 0.5) * 256.0 / BINS as f64;
    Rgb::new(r, g, b)
}

pub fn rgb_to_hex(rgb: &Rgb) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        rgb.r as u32, rgb.g as u32, rgb.b as u32
    )
}

#[derive(Debug, PartialEq)]
pub struct Colors {
    pub background: String,
    pub foreground: String,
    pub accent: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ColorExtractorError {
    #[error("libvips executable was not found: {0}")]
    CommandNotFound(String),
    #[error("libvips operation {operation} failed: {message}")]
    Operation { operation: String, message: String },
    #[error("libvips returned an invalid {field}: {value:?}")]
    InvalidOutput { field: &'static str, value: String },
    #[error("could not create temporary workspace: {0}")]
    TemporaryWorkspace(#[from] std::io::Error),
}

fn run_vips<I, S>(
    vips_binary: &Path,
    operation: &str,
    arguments: I,
) -> Result<String, ColorExtractorError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new(vips_binary)
        .arg(operation)
        .args(arguments)
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ColorExtractorError::CommandNotFound(vips_binary.display().to_string())
            } else {
                ColorExtractorError::Operation {
                    operation: operation.to_owned(),
                    message: error.to_string(),
                }
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(ColorExtractorError::Operation {
            operation: operation.to_owned(),
            message: if stderr.is_empty() {
                output.status.to_string()
            } else {
                stderr
            },
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn image_dimension(
    vips_binary: &Path,
    image: &Path,
    field: &'static str,
) -> Result<i64, ColorExtractorError> {
    let vipsheader_binary = vips_binary.with_file_name("vipsheader");
    let output = Command::new(&vipsheader_binary)
        .args(["-f", field])
        .arg(image)
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ColorExtractorError::CommandNotFound(vipsheader_binary.display().to_string())
            } else {
                ColorExtractorError::Operation {
                    operation: "vipsheader".to_owned(),
                    message: error.to_string(),
                }
            }
        })?;
    if !output.status.success() {
        return Err(ColorExtractorError::Operation {
            operation: "vipsheader".to_owned(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let output = String::from_utf8_lossy(&output.stdout).into_owned();
    output
        .trim()
        .parse()
        .map_err(|_| ColorExtractorError::InvalidOutput {
            field,
            value: output,
        })
}

fn palette_from_vips_image(
    vips_binary: &Path,
    directory: &Path,
    prefix: &str,
    image: &Path,
) -> Result<Vec<Rgb>, ColorExtractorError> {
    let histogram = directory.join(format!("{prefix}-hist.v"));
    let unfolded = directory.join(format!("{prefix}-unfolded.v"));

    run_vips(
        vips_binary,
        "hist_find_ndim",
        [
            image.as_os_str().to_owned(),
            histogram.as_os_str().to_owned(),
            OsString::from("--bins"),
            OsString::from(BINS.to_string()),
        ],
    )?;
    run_vips(
        vips_binary,
        "bandunfold",
        [
            histogram.as_os_str().to_owned(),
            unfolded.as_os_str().to_owned(),
        ],
    )?;
    let output = run_vips(
        vips_binary,
        "max",
        [
            unfolded.as_os_str().to_owned(),
            OsString::from("--size"),
            OsString::from("10"),
            OsString::from("--out-array"),
            OsString::from("--x-array"),
            OsString::from("--y-array"),
        ],
    )?;

    let mut lines = output.lines();
    let _values = lines.next();
    let xs = lines
        .next()
        .ok_or_else(|| ColorExtractorError::InvalidOutput {
            field: "x_array",
            value: output.clone(),
        })?;
    let ys = lines
        .next()
        .ok_or_else(|| ColorExtractorError::InvalidOutput {
            field: "y_array",
            value: output.clone(),
        })?;
    let parse_coordinates =
        |field: &'static str, line: &str| -> Result<Vec<i64>, ColorExtractorError> {
            line.split_whitespace()
                .map(|value| {
                    value
                        .parse()
                        .map_err(|_| ColorExtractorError::InvalidOutput {
                            field,
                            value: line.to_owned(),
                        })
                })
                .collect()
        };
    let xs = parse_coordinates("x_array", xs)?;
    let ys = parse_coordinates("y_array", ys)?;
    if xs.len() != ys.len() {
        return Err(ColorExtractorError::InvalidOutput {
            field: "coordinate arrays",
            value: output,
        });
    }

    let mut palette: Vec<Rgb> = xs
        .into_iter()
        .zip(ys)
        .map(|(x, y)| rgb_from_hist_xy(x, y))
        .collect();
    palette.reverse();
    Ok(palette)
}

pub fn palettes_from_libvips(
    path: impl AsRef<Path>,
    vips_binary: impl AsRef<Path>,
) -> Result<(Vec<Rgb>, Vec<Rgb>), ColorExtractorError> {
    let path = path.as_ref();
    let vips_binary = vips_binary.as_ref();
    let workspace = tempfile::tempdir()?;
    let directory = workspace.path();
    let thumbnail = directory.join("thumbnail.v");
    let srgb = directory.join("srgb.v");
    let image = directory.join("image.v");

    run_vips(
        vips_binary,
        "thumbnail_image",
        [
            path.as_os_str().to_owned(),
            thumbnail.as_os_str().to_owned(),
            OsString::from("100"),
        ],
    )?;
    run_vips(
        vips_binary,
        "colourspace",
        [
            thumbnail.as_os_str().to_owned(),
            srgb.as_os_str().to_owned(),
            OsString::from("srgb"),
        ],
    )?;
    run_vips(
        vips_binary,
        "extract_band",
        [
            srgb.as_os_str().to_owned(),
            image.as_os_str().to_owned(),
            OsString::from("0"),
            OsString::from("--n"),
            OsString::from("3"),
        ],
    )?;

    let width = image_dimension(vips_binary, &image, "width")?;
    let height = image_dimension(vips_binary, &image, "height")?;
    let block_edge_dim = ((height as f64) * 0.25).floor() as i64;
    let line_edge_dim = ((width as f64) * 0.25).floor() as i64;

    let top = directory.join("top.v");
    let bottom = directory.join("bottom.v");
    let left = directory.join("left.v");
    let right = directory.join("right.v");
    for (output, left_offset, top_offset, crop_width, crop_height) in [
        (&top, 0, 0, width, block_edge_dim),
        (&bottom, 0, height - block_edge_dim, width, block_edge_dim),
        (
            &left,
            0,
            block_edge_dim,
            line_edge_dim,
            height - (block_edge_dim * 2),
        ),
        (
            &right,
            width - line_edge_dim,
            block_edge_dim,
            line_edge_dim,
            height - (block_edge_dim * 2),
        ),
    ] {
        run_vips(
            vips_binary,
            "crop",
            [
                image.as_os_str().to_owned(),
                output.as_os_str().to_owned(),
                OsString::from(left_offset.to_string()),
                OsString::from(top_offset.to_string()),
                OsString::from(crop_width.to_string()),
                OsString::from(crop_height.to_string()),
            ],
        )?;
    }

    let top_bottom = directory.join("top-bottom.v");
    let with_left = directory.join("with-left.v");
    let edge = directory.join("edge.v");
    for (first, second, output, direction) in [
        (&top, &bottom, &top_bottom, "vertical"),
        (&top_bottom, &left, &with_left, "horizontal"),
        (&with_left, &right, &edge, "horizontal"),
    ] {
        run_vips(
            vips_binary,
            "join",
            [
                first.as_os_str().to_owned(),
                second.as_os_str().to_owned(),
                output.as_os_str().to_owned(),
                OsString::from(direction),
            ],
        )?;
    }

    Ok((
        palette_from_vips_image(vips_binary, directory, "background", &edge)?,
        palette_from_vips_image(vips_binary, directory, "foreground", &image)?,
    ))
}

pub fn extract_colors_from_file(
    path: impl AsRef<Path>,
    vips_binary: impl AsRef<Path>,
) -> Result<Option<Colors>, ColorExtractorError> {
    let (background, foreground) = palettes_from_libvips(path, vips_binary)?;
    Ok(extract_colors(&background, &foreground))
}

fn first_max_by<F: Fn(&Rgb) -> f64>(items: &[Rgb], key: F) -> &Rgb {
    let mut best = &items[0];
    let mut best_key = key(best);
    for item in &items[1..] {
        let k = key(item);
        if k > best_key {
            best_key = k;
            best = item;
        }
    }
    best
}

pub fn extract_colors(background_palette: &[Rgb], foreground_palette: &[Rgb]) -> Option<Colors> {
    let background_color = *background_palette
        .first()
        .or_else(|| foreground_palette.first())?;

    let mut foreground_colors: Vec<Rgb> = Vec::new();

    let mut chosen1: Option<usize> = None;
    let mut max_distance = 0.0;
    for (i, color) in foreground_palette.iter().enumerate() {
        let distance = color_diff_between(&background_color, color);
        let contrast = w3c_contrast(&background_color, color);
        if distance > max_distance && contrast >= ACCENT_MIN_CONTRAST {
            max_distance = distance;
            chosen1 = Some(i);
        }
    }
    if let Some(i) = chosen1 {
        foreground_colors.push(foreground_palette[i]);
    }

    let mut chosen2: Option<usize> = None;
    let mut max_distance = 0.0;
    for (i, color) in foreground_palette.iter().enumerate() {
        let distance = color_diff_between(&background_color, color);
        let contrast = w3c_contrast(&background_color, color);
        if distance > max_distance && contrast >= MIN_CONTRAST && Some(i) != chosen1 {
            max_distance = distance;
            chosen2 = Some(i);
        }
    }
    if let Some(i) = chosen2 {
        foreground_colors.push(foreground_palette[i]);
    }

    let fills = 2 - foreground_colors.len();
    for i in 0..fills {
        foreground_colors.push(lighten_or_darken(&background_color, 35 + (i as i64 * 15)));
    }

    let foreground_color = *first_max_by(&foreground_colors, |rgb| {
        w3c_contrast(&background_color, rgb)
    });
    let accent_color = *first_max_by(&foreground_colors, |rgb| {
        rgb_to_hsl(rgb.r, rgb.g, rgb.b)[1] as f64
    });

    Some(Colors {
        background: rgb_to_hex(&background_color),
        foreground: rgb_to_hex(&foreground_color),
        accent: rgb_to_hex(&accent_color),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_matches_known_values() {
        let yellow = Rgb::new(255.0, 255.0, 0.0);
        let gold = Rgb::new(255.0, 215.0, 0.0);
        assert_eq!(color_diff_between(&yellow, &gold), 11.584521223499245);
        let blue = Rgb::new(0.0, 0.0, 255.0);
        let red = Rgb::new(255.0, 0.0, 0.0);
        assert_eq!(color_diff_between(&blue, &red), 52.87867414046132);
    }

    #[test]
    fn hex_truncates_floats() {
        assert_eq!(rgb_to_hex(&Rgb::new(12.8, 250.2, 7.5)), "#0cfa07");
    }

    #[test]
    fn hist_xy_uses_integer_division() {
        let c = rgb_from_hist_xy(37, 4);
        assert_eq!(c.r, 89.6);
    }
}
