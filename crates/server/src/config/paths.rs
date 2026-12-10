use std::path::{Path, PathBuf};

fn is_rails_root(path: &Path) -> bool {
    path.join("config/settings.yml").is_file()
}

fn nearest_rails_root(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|candidate| is_rails_root(candidate))
        .map(Path::to_path_buf)
}

fn discover_rails_root(current: &Path, installed: &Path) -> PathBuf {
    nearest_rails_root(current)
        .or_else(|| is_rails_root(installed).then(|| installed.to_path_buf()))
        .unwrap_or_else(|| current.to_path_buf())
}

fn configured_rails_root(environment: &crate::config::Env) -> Option<PathBuf> {
    crate::config::env::get(environment, "RAILS_ROOT").map(PathBuf::from)
}

pub fn rails_root(environment: &crate::config::Env) -> PathBuf {
    static DISCOVERED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    configured_rails_root(environment).unwrap_or_else(|| {
        DISCOVERED
            .get_or_init(|| {
                let current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                discover_rails_root(&current, Path::new("/home/mastodon/live"))
            })
            .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(path: &Path) {
        std::fs::create_dir_all(path.join("config")).unwrap();
        std::fs::write(path.join("config/settings.yml"), "settings").unwrap();
    }

    #[test]
    fn an_explicit_root_always_wins() {
        let environment = [("RAILS_ROOT".to_owned(), "/explicit".to_owned())]
            .into_iter()
            .collect();
        assert_eq!(
            configured_rails_root(&environment).as_deref(),
            Some(Path::new("/explicit"))
        );
        assert_eq!(rails_root(&environment), Path::new("/explicit"));
    }

    #[test]
    fn deployment_roots_are_discovered_without_build_paths() {
        let temp = tempfile::tempdir().unwrap();
        let current_root = temp.path().join("current");
        let installed_root = temp.path().join("installed");
        root(&current_root);
        root(&installed_root);
        let nested = current_root.join("tmp/work");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(discover_rails_root(&nested, &installed_root), current_root);
        assert_eq!(
            discover_rails_root(temp.path(), &installed_root),
            installed_root
        );
    }
}
