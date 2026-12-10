use super::env::{self, Env};

pub fn denylist(environment: &Env) -> String {
    env::get(environment, "EMAIL_DOMAIN_DENYLIST")
        .or_else(|| env::get(environment, "EMAIL_DOMAIN_BLACKLIST"))
        .unwrap_or_default()
        .to_owned()
}

pub fn allowlist(environment: &Env) -> String {
    env::get(environment, "EMAIL_DOMAIN_ALLOWLIST")
        .or_else(|| env::get(environment, "EMAIL_DOMAIN_WHITELIST"))
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_names_win_over_the_legacy_ones() {
        let both = Env::from([
            ("EMAIL_DOMAIN_DENYLIST".to_owned(), "new.example".to_owned()),
            (
                "EMAIL_DOMAIN_BLACKLIST".to_owned(),
                "old.example".to_owned(),
            ),
        ]);
        assert_eq!(denylist(&both), "new.example");
    }

    #[test]
    fn the_legacy_names_still_apply() {
        let legacy = Env::from([(
            "EMAIL_DOMAIN_WHITELIST".to_owned(),
            "old.example".to_owned(),
        )]);
        assert_eq!(allowlist(&legacy), "old.example");
    }

    #[test]
    fn an_empty_value_is_kept_rather_than_falling_through() {
        let empty = Env::from([
            ("EMAIL_DOMAIN_DENYLIST".to_owned(), String::new()),
            (
                "EMAIL_DOMAIN_BLACKLIST".to_owned(),
                "old.example".to_owned(),
            ),
        ]);
        assert_eq!(denylist(&empty), "");
    }

    #[test]
    fn an_unset_pair_is_the_empty_string() {
        assert_eq!(denylist(&Env::new()), "");
        assert_eq!(allowlist(&Env::new()), "");
    }
}
