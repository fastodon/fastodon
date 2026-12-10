use std::path::Path;

use mastodon::support::color_extractor::{
    extract_colors_from_file, palettes_from_libvips, ColorExtractorError, Rgb,
};

fn rgb(values: [f64; 3]) -> Rgb {
    Rgb::new(values[0], values[1], values[2])
}

#[test]
fn libvips_palettes_match_the_ruby_pipeline() {
    if std::process::Command::new("vips")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }

    let path = Path::new(env!("MASTODON_WORKSPACE_ROOT"))
        .join("crates/server/tests/fixtures/files/600x400.webp");
    let (background, foreground) = palettes_from_libvips(path, "vips").expect("libvips extraction");

    let expected_background = [
        [12.8, 12.8, 12.8],
        [38.4, 140.8, 217.6],
        [243.2, 243.2, 243.2],
        [12.8, 243.2, 243.2],
        [12.8, 115.2, 243.2],
        [12.8, 12.8, 243.2],
        [64.0, 140.8, 192.0],
        [64.0, 115.2, 192.0],
        [12.8, 89.6, 166.4],
        [38.4, 140.8, 192.0],
    ]
    .map(rgb);
    let expected_foreground = [
        [12.8, 12.8, 12.8],
        [38.4, 140.8, 217.6],
        [243.2, 243.2, 243.2],
        [12.8, 243.2, 243.2],
        [217.6, 243.2, 243.2],
        [64.0, 166.4, 217.6],
        [12.8, 115.2, 243.2],
        [140.8, 192.0, 217.6],
        [12.8, 12.8, 243.2],
        [64.0, 140.8, 217.6],
    ]
    .map(rgb);

    assert_eq!(background, expected_background);
    assert_eq!(foreground, expected_foreground);
    assert!(extract_colors_from_file(
        Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .join("crates/server/tests/fixtures/files/monochrome.png"),
        "vips"
    )
    .expect("complete extraction")
    .is_some());
}

#[test]
fn missing_vips_is_a_distinct_error() {
    let error = palettes_from_libvips("does-not-matter.png", "/definitely/missing/mastodon-vips")
        .expect_err("missing executable");
    assert!(matches!(error, ColorExtractorError::CommandNotFound(_)));
}
