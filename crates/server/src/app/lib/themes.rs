use std::path::Path;

pub const DARK: &str = "#181820";
pub const LIGHT: &str = "#ffffff";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Yaml(#[from] serde_yaml::Error),
    #[error("themes configuration must be a mapping with string keys")]
    Shape,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Themes {
    names: Vec<String>,
    /// Each theme's `colors` list, when its entry is a mapping that has one.
    colors: Vec<(String, Vec<String>)>,
}

impl Themes {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        let source = std::fs::read_to_string(path)?;
        let value: serde_yaml::Value = serde_yaml::from_str(&source)?;
        let serde_yaml::Value::Mapping(mapping) = value else {
            return Err(Error::Shape);
        };
        let names = mapping
            .keys()
            .map(|key| key.as_str().map(str::to_owned).ok_or(Error::Shape))
            .collect::<Result<Vec<_>, _>>()?;
        let colors = mapping
            .iter()
            .filter_map(|(key, entry)| {
                let serde_yaml::Value::Sequence(colors) = entry.get("colors")? else {
                    return None;
                };
                let colors: Vec<String> = colors
                    .iter()
                    .filter_map(|color| color.as_str().map(str::to_owned))
                    .collect();
                (!colors.is_empty()).then(|| (key.as_str().unwrap_or_default().to_owned(), colors))
            })
            .collect();
        Ok(Self { names, colors })
    }

    pub fn load_default() -> Result<Self, Error> {
        Self::load(
            crate::config::paths::rails_root(crate::config::env::process())
                .join("config/themes.yml"),
        )
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// `Themes#available_theme_colors`: [] unless the theme's entry is a mapping with colors.
    pub fn available_theme_colors(&self, theme: &str) -> &[String] {
        self.colors
            .iter()
            .find(|(name, _)| name == theme)
            .map_or(&[], |(_, colors)| colors.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_theme_and_colors_match_rails() {
        let themes = Themes::load_default().unwrap();
        assert_eq!(themes.names(), ["default"]);
        assert_eq!(
            themes.available_theme_colors("default"),
            ["indigo", "lime", "pink", "orange", "cyan"]
        );
        assert!(themes.available_theme_colors("contrast").is_empty());
        assert_eq!(DARK, "#181820");
        assert_eq!(LIGHT, "#ffffff");
    }

    #[test]
    fn names_preserve_yaml_key_order() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("themes.yml");
        std::fs::write(&path, "default: a\ncontrast: b\nalternate: c\n").unwrap();
        assert_eq!(
            Themes::load(path).unwrap().names(),
            ["default", "contrast", "alternate"]
        );
    }
}
