use std::collections::HashMap;
use std::path::{Path, PathBuf};

// Upstream also loads lib/assets; its four wordmark files live in app/assets/images here.
pub const LOAD_PATH: [&str; 3] = [
    "app/assets/images",
    "app/assets/material-icons",
    "app/assets/phosphor-icons",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assets {
    svgs: HashMap<String, String>,
}

impl Assets {
    pub fn resolve(rails_root: &Path) -> Self {
        Self::from_paths(LOAD_PATH.iter().map(|path| rails_root.join(path)).collect())
    }

    pub fn from_paths(paths: Vec<PathBuf>) -> Self {
        let mut svgs = HashMap::new();
        for root in &paths {
            load_svgs(root, "", &mut svgs);
        }
        Self { svgs }
    }

    pub fn from_svgs(svgs: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            svgs: svgs.into_iter().collect(),
        }
    }

    pub fn read(&self, logical_path: &str) -> Option<&str> {
        self.svgs.get(logical_path).map(String::as_str)
    }

    pub fn material_symbol(&self, icon: &str) -> Option<&str> {
        self.read(&material_symbol_path(icon))
    }

    pub fn phosphor_icon(&self, icon: &str) -> Option<&str> {
        self.read(&phosphor_icon_path(icon))
    }
}

pub fn material_symbol_path(icon: &str) -> String {
    format!("400-24px/{icon}.svg")
}

pub fn phosphor_icon_path(icon: &str) -> String {
    format!("regular/{icon}.svg")
}

fn load_svgs(directory: &Path, prefix: &str, svgs: &mut HashMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let logical_path = format!("{prefix}{name}");
        if path.is_dir() {
            load_svgs(&path, &format!("{logical_path}/"), svgs);
        } else if path.extension().is_some_and(|extension| extension == "svg")
            && !svgs.contains_key(&logical_path)
        {
            if let Ok(contents) = std::fs::read_to_string(&path) {
                svgs.insert(logical_path, contents);
            }
        }
    }
}
