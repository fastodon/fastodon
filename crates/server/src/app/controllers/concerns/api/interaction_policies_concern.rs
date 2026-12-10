use crate::app::lib::interaction_policy::POLICY_FLAGS;
use crate::error::{AppError, AppResult};
use crate::vendor::ruby_string::is_blank;

pub const APPROVAL_POLICY_SHIFT: u32 = 16;

fn flag(name: &str) -> u32 {
    POLICY_FLAGS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
        .unwrap_or(0)
}

pub fn quote_approval_policy(value: &str) -> AppResult<i32> {
    match value {
        "public" => Ok((flag("public") << APPROVAL_POLICY_SHIFT) as i32),
        "followers" => Ok((flag("followers") << APPROVAL_POLICY_SHIFT) as i32),
        "nobody" => Ok(0),
        _ => Err(AppError::Validation(
            "Quote approval policy is invalid".to_owned(),
        )),
    }
}

pub fn quote_approval_policy_or_default(
    value: Option<&str>,
    default_quote_policy: &str,
) -> AppResult<i32> {
    let chosen = value
        .filter(|value| !is_blank(value))
        .unwrap_or(default_quote_policy);
    quote_approval_policy(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_is_the_flag_shifted_into_the_approval_half() {
        assert_eq!(quote_approval_policy("public").unwrap(), 2 << 16);
        assert_eq!(quote_approval_policy("followers").unwrap(), 4 << 16);
        assert_eq!(quote_approval_policy("nobody").unwrap(), 0);
        assert!(quote_approval_policy("anyone").is_err());
    }

    #[test]
    fn a_blank_value_falls_back_to_the_user_default() {
        assert_eq!(
            quote_approval_policy_or_default(None, "followers").unwrap(),
            4 << 16
        );
        assert_eq!(
            quote_approval_policy_or_default(Some("  "), "public").unwrap(),
            2 << 16
        );
        assert_eq!(
            quote_approval_policy_or_default(Some("nobody"), "public").unwrap(),
            0
        );
    }
}
