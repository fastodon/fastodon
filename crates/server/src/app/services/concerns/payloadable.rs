use serde_json::Value;

use crate::app::lib::activitypub::linked_data_signature::{
    LinkedDataSignature, SignError, SigningCreator,
};
use crate::app::serializers::ap_serializer::Doc;
use crate::vendor::json_ld::context::DocumentLoader;

#[derive(Default)]
pub struct SignOptions<'a> {
    pub signer: Option<&'a SigningCreator>,
    pub sign_with: Option<&'a str>,
    pub always_sign: bool,
}

pub fn signing_enabled(authorized_fetch_mode: bool) -> bool {
    !authorized_fetch_mode
}

pub fn should_sign(
    record_signs: bool,
    options: &SignOptions<'_>,
    authorized_fetch_mode: bool,
) -> bool {
    record_signs
        && options.signer.is_some()
        && (options.always_sign || signing_enabled(authorized_fetch_mode))
}

pub async fn serialize_payload(
    doc: &Doc,
    record_signs: bool,
    options: &SignOptions<'_>,
    authorized_fetch_mode: bool,
    created: &str,
    loader: &dyn DocumentLoader,
) -> Result<Value, SignError> {
    let payload = crate::app::serializers::ap_serializer::render(doc);

    if !should_sign(record_signs, options, authorized_fetch_mode) {
        return Ok(payload);
    }

    let signer = options.signer.expect("should_sign requires a signer");
    LinkedDataSignature::new(payload)
        .sign_detached(signer, options.sign_with, created, loader)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creator() -> SigningCreator {
        SigningCreator {
            key_uri: "https://example.com/users/alice#main-key".to_owned(),
            public_key: String::new(),
            private_key: None,
        }
    }

    #[test]
    fn signing_is_off_exactly_when_authorized_fetch_is_on() {
        assert!(signing_enabled(false));
        assert!(!signing_enabled(true));
    }

    #[test]
    fn a_payload_is_signed_only_with_a_signer_a_willing_record_and_a_reason() {
        let creator = creator();
        let with_signer = SignOptions {
            signer: Some(&creator),
            ..SignOptions::default()
        };

        assert!(should_sign(true, &with_signer, false));
        assert!(
            !should_sign(true, &with_signer, true),
            "authorized fetch mode turns signing off"
        );
        assert!(
            should_sign(
                true,
                &SignOptions {
                    signer: Some(&creator),
                    always_sign: true,
                    ..SignOptions::default()
                },
                true
            ),
            "always_sign overrides authorized fetch mode"
        );
        assert!(
            !should_sign(false, &with_signer, false),
            "a record that does not sign is never signed"
        );
        assert!(
            !should_sign(true, &SignOptions::default(), false),
            "no signer, no signature"
        );
    }
}
