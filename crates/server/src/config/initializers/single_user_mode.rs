use super::env::{self, Env};

pub fn single_user_mode(environment: &Env) -> bool {
    env::is_true(environment, "SINGLE_USER_MODE")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_string_enables_it() {
        assert!(!single_user_mode(&Env::new()));
        assert!(single_user_mode(&Env::from([(
            "SINGLE_USER_MODE".to_owned(),
            "true".to_owned()
        )])));
        assert!(!single_user_mode(&Env::from([(
            "SINGLE_USER_MODE".to_owned(),
            "TRUE".to_owned()
        )])));
        assert!(!single_user_mode(&Env::from([(
            "SINGLE_USER_MODE".to_owned(),
            "1".to_owned()
        )])));
    }
}
