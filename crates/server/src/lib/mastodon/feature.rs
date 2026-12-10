use crate::vendor::ruby_string;

pub fn enabled_features(experimental_features: Option<&str>) -> Vec<String> {
    let raw = experimental_features.unwrap_or("");
    let mut parts: Vec<&str> = raw.split(',').collect();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    parts
        .iter()
        .map(|part| ruby_string::strip(part).to_owned())
        .collect()
}

pub fn feature_enabled(feature: &str, enabled_features: &[String]) -> bool {
    enabled_features.iter().any(|f| f == feature)
}

/// `Mastodon::Feature.moderation_subscriptions_enabled?`.
pub fn moderation_subscriptions_enabled(experimental_features: Option<&str>) -> bool {
    feature_enabled(
        "moderation_subscriptions",
        &enabled_features(experimental_features),
    )
}

pub fn process_enabled_features() -> Vec<String> {
    let config = crate::config::mastodon::MastodonConfig::from_process();
    enabled_features(config.experimental_features.as_deref())
}

pub fn process_feature_enabled(feature: &str) -> bool {
    feature_enabled(feature, &process_enabled_features())
}

pub fn is_enabled(method_name: &str, enabled_features: &[String]) -> Option<bool> {
    let feature = method_name.strip_suffix("_enabled?")?;
    Some(feature_enabled(feature, enabled_features))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feats(s: Option<&str>) -> Vec<String> {
        enabled_features(s)
    }

    #[test]
    fn parses_the_config_list() {
        assert_eq!(feats(None), Vec::<String>::new());
        assert_eq!(feats(Some("")), Vec::<String>::new());
        assert_eq!(feats(Some("fasp")), vec!["fasp"]);
        assert_eq!(feats(Some(" a , b ,c ")), vec!["a", "b", "c"]);
        assert_eq!(feats(Some("a,,b")), vec!["a", "", "b"]);
        assert_eq!(feats(Some("a,")), vec!["a"]);
        assert_eq!(feats(Some(" ")), vec![""]);
    }

    #[test]
    fn membership_and_suffix() {
        let features = feats(Some("fasp, quotes"));
        assert!(feature_enabled("fasp", &features));
        assert!(feature_enabled("quotes", &features));
        assert!(!feature_enabled("nope", &features));

        assert_eq!(is_enabled("fasp_enabled?", &features), Some(true));
        assert_eq!(is_enabled("nope_enabled?", &features), Some(false));
        assert_eq!(is_enabled("something_else", &features), None);
    }
}
