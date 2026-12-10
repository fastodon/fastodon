use crate::config::env::{self, Env};
use crate::config::MastodonConfig;
use crate::vendor::psych::Value;

/// `AuthorizedFetchHelper#authorized_fetch_mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    None,
    Actors,
    All,
}

impl Mode {
    /// `Form::AdminSettings::AUTHORIZED_FETCH_MODES`, in order.
    pub const ALL: [Mode; 3] = [Mode::None, Mode::Actors, Mode::All];

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::None => "none",
            Mode::Actors => "actors",
            Mode::All => "all",
        }
    }

    /// `case ENV.fetch('AUTHORIZED_FETCH') { Setting.authorized_fetch }`: `true`, `'true'` and
    /// `'all'` sign everything, `false`, `'false'` and `'none'` nothing, anything else (an unset
    /// setting among them) the actors only.
    pub fn resolve(authorized_fetch_env: Option<&str>, setting: &Value) -> Mode {
        let value = match authorized_fetch_env {
            Some(env) => Value::Str(env.to_owned()),
            None => setting.clone(),
        };
        match value {
            Value::Bool(true) => Mode::All,
            Value::Bool(false) => Mode::None,
            Value::Str(text) => match text.as_str() {
                "true" | "all" => Mode::All,
                "false" | "none" => Mode::None,
                _ => Mode::Actors,
            },
            _ => Mode::Actors,
        }
    }
}

/// `authorized_fetch_mode?`.
pub fn authorized_fetch_mode(mode: Mode, limited_federation_mode: bool) -> bool {
    mode == Mode::All || limited_federation_mode
}

/// `actors_require_signature?`.
pub fn actors_require_signature(mode: Mode, limited_federation_mode: bool) -> bool {
    matches!(mode, Mode::Actors | Mode::All) || limited_federation_mode
}

pub fn authorized_fetch_overridden(
    authorized_fetch_env_present: bool,
    limited_federation_mode: bool,
) -> bool {
    authorized_fetch_env_present || limited_federation_mode
}

pub fn authorized_fetch_overridden_for(env_values: &Env, config: &MastodonConfig) -> bool {
    authorized_fetch_overridden(
        env::get(env_values, "AUTHORIZED_FETCH").is_some(),
        config.limited_federation_mode,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_env_overrides_the_setting() {
        assert_eq!(Mode::resolve(Some("true"), &Value::Bool(false)), Mode::All);
        assert_eq!(Mode::resolve(Some("false"), &Value::Bool(true)), Mode::None);
        assert_eq!(Mode::resolve(Some(""), &Value::Bool(true)), Mode::Actors);
        assert_eq!(
            Mode::resolve(Some("TRUE"), &Value::Bool(true)),
            Mode::Actors
        );
    }

    #[test]
    fn the_setting_holds_a_legacy_boolean_or_a_mode() {
        assert_eq!(Mode::resolve(None, &Value::Bool(true)), Mode::All);
        assert_eq!(
            Mode::resolve(None, &Value::Str("none".to_owned())),
            Mode::None
        );
        assert_eq!(Mode::resolve(None, &Value::Null), Mode::Actors);
    }

    #[test]
    fn limited_federation_requires_signatures() {
        assert!(authorized_fetch_mode(Mode::None, true));
        assert!(actors_require_signature(Mode::None, true));
        assert!(!authorized_fetch_mode(Mode::Actors, false));
        assert!(actors_require_signature(Mode::Actors, false));
    }

    #[test]
    fn overridden_reads_the_env_and_config() {
        let mut env = Env::new();
        env.insert("AUTHORIZED_FETCH".to_owned(), "false".to_owned());
        let mut config = MastodonConfig::default();
        assert!(authorized_fetch_overridden_for(&env, &config));
        env.remove("AUTHORIZED_FETCH");
        assert!(!authorized_fetch_overridden_for(&env, &config));
        config.limited_federation_mode = true;
        assert!(authorized_fetch_overridden_for(&env, &config));
    }
}
