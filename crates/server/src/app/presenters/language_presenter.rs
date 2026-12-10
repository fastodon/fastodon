#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub code: Option<String>,
    pub name: Option<String>,
}

impl Language {
    pub fn new(code: &str) -> Self {
        let name = crate::app::helpers::languages_helper::supported_locales()
            .iter()
            .find_map(|(candidate, names)| (candidate == code).then(|| names.0.clone()));
        Self {
            code: Some(code.to_owned()),
            name,
        }
    }

    pub fn all() -> Vec<Self> {
        crate::app::helpers::languages_helper::supported_locales()
            .iter()
            .map(|(code, names)| Self {
                code: Some(code.clone()),
                name: Some(names.0.clone()),
            })
            .collect()
    }
}
