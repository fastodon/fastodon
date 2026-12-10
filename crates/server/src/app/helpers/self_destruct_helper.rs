use crate::vendor::message_verifier::{self, MessageVerifier};
use crate::vendor::ruby_json::Node;
use crate::vendor::ruby_string::is_blank;

pub const VERIFY_PURPOSE: &str = "self-destruct";

pub fn verifier(secret_key_base: &str) -> MessageVerifier {
    MessageVerifier::for_rails(secret_key_base, VERIFY_PURPOSE)
}

pub fn self_destruct(
    value: Option<&str>,
    local_domain: &str,
    secret_key_base: &str,
) -> Result<bool, message_verifier::Error> {
    let Some(value) = value.filter(|value| !is_blank(value)) else {
        return Ok(false);
    };
    match verifier(secret_key_base).verify(value) {
        Ok(Node::Str(verified_domain)) => Ok(verified_domain == local_domain),
        Ok(_) => Ok(false),
        Err(message_verifier::Error::InvalidSignature) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_destruct_follows_the_rails_branches() {
        let secret = "0123456789abcdef".repeat(8);
        let signed = verifier(&secret).generate_string("social.example");
        assert!(self_destruct(Some(&signed), "social.example", &secret).unwrap());
        assert!(!self_destruct(Some(&signed), "other.example", &secret).unwrap());
        assert!(!self_destruct(None, "social.example", &secret).unwrap());
        assert!(!self_destruct(Some("   "), "social.example", &secret).unwrap());
        assert!(!self_destruct(Some("invalid"), "social.example", &secret).unwrap());
    }
}
