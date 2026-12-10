use mastodon::app::lib::fast_geometry_parser::{
    from_file, Geometry, NotIdentifiedByImageMagickError,
};

const FIXTURE: &str = include_str!("fixtures/fast_image_sizes.tsv");

fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
        .join("crates/server/tests/fixtures/files")
        .join(name)
}

#[test]
fn every_fixture_size_matches_the_fastimage_gem() {
    let mut compared = 0;
    for line in FIXTURE.lines().filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let name = fields.next().expect("a file name");
        let kind = fields.next().expect("a type");
        let width: u32 = fields.next().unwrap().parse().unwrap();
        let height: u32 = fields.next().unwrap().parse().unwrap();

        let path = fixture_path(name);
        if !path.exists() {
            continue;
        }
        assert_eq!(
            from_file(&path),
            Ok(Geometry { width, height }),
            "{name} ({kind})"
        );
        compared += 1;
    }
    assert!(compared >= 14, "compared only {compared} fixtures");
}

#[test]
fn a_non_image_is_not_identified() {
    assert_eq!(
        from_file(fixture_path("imports.txt")),
        Err(NotIdentifiedByImageMagickError)
    );
    assert_eq!(
        from_file(fixture_path("boop.mp3")),
        Err(NotIdentifiedByImageMagickError)
    );
}
