use std::sync::LazyLock;

use mastodon::config::propshaft::{material_symbol_path, phosphor_icon_path, Assets};

const CATALOG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/application_helper.json"
);

static ICONS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(CATALOG).unwrap_or_else(|error| panic!("{CATALOG}: {error}")),
    )
    .expect("icon catalog parses");
    fixture["material_symbols"]
        .as_array()
        .expect("material_symbols")
        .iter()
        .map(|row| row["icon"].as_str().expect("icon").to_owned())
        .collect()
});

static PHOSPHOR_ICONS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(CATALOG).unwrap_or_else(|error| panic!("{CATALOG}: {error}")),
    )
    .expect("icon catalog parses");
    fixture["phosphor_icons"]
        .as_array()
        .expect("phosphor_icons")
        .iter()
        .map(|row| row["icon"].as_str().expect("icon").to_owned())
        .collect()
});

static ASSETS: LazyLock<Assets> = LazyLock::new(|| stub("<svg role=\"img\"></svg>"));
static ASSETS_CLASS_FIRST: LazyLock<Assets> =
    LazyLock::new(|| stub("<svg class=\"\" role=\"img\"></svg>"));
static ASSETS_WITHOUT_ROLE: LazyLock<Assets> = LazyLock::new(|| stub("<svg></svg>"));

pub fn assets() -> &'static Assets {
    &ASSETS
}

pub fn assets_class_first() -> &'static Assets {
    &ASSETS_CLASS_FIRST
}

pub fn assets_without_role() -> &'static Assets {
    &ASSETS_WITHOUT_ROLE
}

pub fn assets_with(files: &[(&str, &str)]) -> Assets {
    Assets::from_svgs(
        icons("<svg role=\"img\"></svg>")
            .chain(inline_svgs())
            .chain(
                files
                    .iter()
                    .map(|(name, source)| ((*name).to_owned(), (*source).to_owned())),
            ),
    )
}

const INLINE_SVGS: [&str; 3] = [
    "logo-symbol-icon.svg",
    "logo-symbol-wordmark.svg",
    "check.svg",
];

fn stub(source: &str) -> Assets {
    Assets::from_svgs(icons(source).chain(inline_svgs()).chain(phosphor_stubs()))
}

/// Bare phosphor icons: the views' generators stub `phosphor_icon` as the empty icon with its
/// attributes, and `application_helper_differential` checks the real files.
fn phosphor_stubs() -> impl Iterator<Item = (String, String)> {
    PHOSPHOR_ICONS
        .iter()
        .map(|icon| (phosphor_icon_path(icon), "<svg></svg>".to_owned()))
}

fn inline_svgs() -> impl Iterator<Item = (String, String)> {
    INLINE_SVGS
        .iter()
        .map(|name| ((*name).to_owned(), format!("<svg class=\"{name}\"></svg>")))
}

fn icons(source: &str) -> impl Iterator<Item = (String, String)> + '_ {
    ICONS
        .iter()
        .map(move |icon| (material_symbol_path(icon), source.to_owned()))
}

pub fn symbol(icon: &str) -> String {
    format!("<svg role=\"img\" class=\"icon material-{icon}\"></svg> ")
}

pub fn phosphor(icon: &str) -> String {
    format!("<svg aria-hidden=\"true\" class=\"icon phosphor-{icon}\"></svg> ")
}

pub fn symbol_class_first(icon: &str) -> String {
    format!("<svg class=\"icon material-{icon}\" role=\"img\"></svg> ")
}
