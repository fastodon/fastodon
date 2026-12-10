pub const FILTERED_PARAMETERS: [&str; 12] = [
    "passw",
    "email",
    "secret",
    "token",
    "_key",
    "crypt",
    "salt",
    "certificate",
    "otp",
    "ssn",
    "cvv",
    "cvc",
];

pub fn is_filtered(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    FILTERED_PARAMETERS
        .iter()
        .any(|needle| name.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_match_is_partial_and_case_insensitive() {
        assert!(is_filtered("password"));
        assert!(is_filtered("Password"));
        assert!(is_filtered("user_email"));
        assert!(is_filtered("secret_key_base"));
        assert!(is_filtered("otp_attempt"));
    }

    #[test]
    fn an_unrelated_name_is_kept() {
        assert!(!is_filtered("username"));
        assert!(!is_filtered("id"));
    }
}
