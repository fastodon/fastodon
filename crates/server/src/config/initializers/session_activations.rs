use super::env::{self, Env};

pub const DEFAULT_MAX_SESSION_ACTIVATIONS: i64 = 10;

pub fn max_session_activations(environment: &Env) -> i64 {
    match env::get(environment, "MAX_SESSION_ACTIVATIONS") {
        Some(value) => crate::vendor::ruby_coerce::to_i(value),
        None => DEFAULT_MAX_SESSION_ACTIVATIONS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_ten() {
        assert_eq!(max_session_activations(&Env::new()), 10);
    }

    #[test]
    fn the_environment_is_read_through_ruby_to_i() {
        assert_eq!(
            max_session_activations(&Env::from([(
                "MAX_SESSION_ACTIVATIONS".to_owned(),
                "25".to_owned()
            )])),
            25
        );
        assert_eq!(
            max_session_activations(&Env::from([(
                "MAX_SESSION_ACTIVATIONS".to_owned(),
                "nonsense".to_owned()
            )])),
            0
        );
    }
}
