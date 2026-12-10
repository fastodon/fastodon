use super::env::{self, Env, RailsEnv};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MastodonConfig {
    pub experimental_features: Option<String>,
    pub limited_federation_mode: bool,
    pub self_destruct_value: Option<String>,
    pub software_update_url: String,
    pub donation_campaigns: DonationCampaigns,
    pub source: Source,
    pub version: VersionMetadata,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DonationCampaigns {
    pub api_url: Option<String>,
    pub environment: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub base_url: Option<String>,
    pub repository: String,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionMetadata {
    pub metadata: Option<String>,
    pub prerelease: Option<String>,
}

/// Deviation: upstream checks `https://api.joinmastodon.org/update-check` unless
/// `UPDATE_CHECK_URL` is set. Those notices describe Mastodon releases, not this server, so the
/// check is off unless an operator sets `UPDATE_CHECK_URL`.
pub const DEFAULT_SOFTWARE_UPDATE_URL: &str = "";

pub const DEFAULT_REPOSITORY: &str = "mastodon/mastodon";

pub const TEST_ONLY_FEATURE: &str = "testing_only";

impl MastodonConfig {
    pub fn resolve(env: &Env, rails_env: RailsEnv) -> Self {
        Self {
            experimental_features: experimental_features(env, rails_env),
            limited_federation_mode: limited_federation_mode(env),
            self_destruct_value: env::get(env, "SELF_DESTRUCT").map(str::to_owned),
            software_update_url: env::fetch(env, "UPDATE_CHECK_URL", DEFAULT_SOFTWARE_UPDATE_URL)
                .to_owned(),
            donation_campaigns: DonationCampaigns {
                api_url: env::get(env, "DONATION_CAMPAIGNS_URL").map(str::to_owned),
                environment: env::get(env, "DONATION_CAMPAIGNS_ENVIRONMENT").map(str::to_owned),
            },
            source: Source {
                base_url: env::get(env, "SOURCE_BASE_URL").map(str::to_owned),
                repository: env::fetch(env, "GITHUB_REPOSITORY", DEFAULT_REPOSITORY).to_owned(),
                tag: env::get(env, "SOURCE_TAG").map(str::to_owned),
            },
            version: VersionMetadata {
                metadata: env::get(env, "MASTODON_VERSION_METADATA").map(str::to_owned),
                prerelease: env::get(env, "MASTODON_VERSION_PRERELEASE").map(str::to_owned),
            },
        }
    }

    pub fn from_process() -> Self {
        let env = env::process();
        Self::resolve(env, RailsEnv::from_env(env))
    }
}

fn experimental_features(env: &Env, rails_env: RailsEnv) -> Option<String> {
    let configured = env::get(env, "EXPERIMENTAL_FEATURES");
    if !rails_env.is_test() {
        return configured.map(str::to_owned);
    }
    Some(match configured {
        Some(value) => format!("{value},{TEST_ONLY_FEATURE}"),
        None => TEST_ONLY_FEATURE.to_owned(),
    })
}

fn limited_federation_mode(env: &Env) -> bool {
    let selected =
        env::get(env, "LIMITED_FEDERATION_MODE").or_else(|| env::get(env, "WHITELIST_MODE"));
    selected == Some("true")
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn empty_limited_federation_mode_still_shadows_whitelist_mode() {
        let e = env(&[("LIMITED_FEDERATION_MODE", ""), ("WHITELIST_MODE", "true")]);
        assert!(!limited_federation_mode(&e));
    }

    #[test]
    fn whitelist_mode_is_the_fallback() {
        assert!(limited_federation_mode(&env(&[("WHITELIST_MODE", "true")])));
        assert!(!limited_federation_mode(&env(&[(
            "WHITELIST_MODE",
            "TRUE"
        )])));
    }

    #[test]
    fn test_environment_appends_testing_only() {
        assert_eq!(
            experimental_features(&env(&[]), RailsEnv::Test).as_deref(),
            Some("testing_only")
        );
        assert_eq!(
            experimental_features(&env(&[("EXPERIMENTAL_FEATURES", "fasp")]), RailsEnv::Test)
                .as_deref(),
            Some("fasp,testing_only")
        );
        assert_eq!(experimental_features(&env(&[]), RailsEnv::Production), None);
    }
}
