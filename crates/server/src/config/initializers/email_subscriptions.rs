use crate::config::env::{self, Env};

pub fn enabled(env: &Env) -> bool {
    !env::is_true(env, "DISABLE_EMAIL_SUBSCRIPTIONS")
}

pub fn enabled_from_process() -> bool {
    enabled(env::process())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn only_the_exact_string_true_disables_it() {
        assert!(enabled(&env(&[])));
        assert!(enabled(&env(&[("DISABLE_EMAIL_SUBSCRIPTIONS", "")])));
        assert!(enabled(&env(&[("DISABLE_EMAIL_SUBSCRIPTIONS", "TRUE")])));
        assert!(enabled(&env(&[("DISABLE_EMAIL_SUBSCRIPTIONS", "1")])));
        assert!(!enabled(&env(&[("DISABLE_EMAIL_SUBSCRIPTIONS", "true")])));
    }
}
