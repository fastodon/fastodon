use crate::vendor::ruby_string;
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::pkey::{PKey, Private};
use openssl::sign::Signer;

pub const REQUEST_TARGET: &str = "(request-target)";

pub struct HttpSignatureDraft {
    keypair: PKey<Private>,
    key_id: String,
}

impl HttpSignatureDraft {
    pub fn new(keypair: PKey<Private>, key_id: impl Into<String>) -> Self {
        Self {
            keypair,
            key_id: key_id.into(),
        }
    }

    pub fn from_pem(private_key_pem: &[u8], key_id: impl Into<String>) -> Result<Self, ErrorStack> {
        Ok(Self::new(
            PKey::private_key_from_pem(private_key_pem)?,
            key_id,
        ))
    }

    pub fn sign(
        &self,
        signed_headers: &[(&str, String)],
        verb: &str,
        path: &str,
        query: Option<&str>,
    ) -> Result<String, ErrorStack> {
        let signed_string = signing_string(signed_headers, verb, path, query);
        let mut signer = Signer::new(MessageDigest::sha256(), &self.keypair)?;
        signer.update(signed_string.as_bytes())?;
        let signature = signer.sign_to_vec()?;
        let signature = crate::vendor::base64::strict_encode64(&signature);
        Ok(sign(
            &self.key_id,
            &signature,
            signed_headers,
            verb,
            path,
            query,
        ))
    }
}

impl HttpSignatureDraft {
    pub fn into_request_signer(self) -> crate::app::lib::request::RequestSigner {
        std::sync::Arc::new(self)
    }
}

/// One keypair signs both ways, as `Keypair#keypair` and `Keypair#linzer_private_key` do for
/// the same RSA key.
impl crate::app::lib::request::RequestSigning for HttpSignatureDraft {
    fn cavage(
        &self,
        covered: &[(String, String)],
        verb: &str,
        url: &str,
    ) -> Result<String, String> {
        let borrowed: Vec<(&str, String)> = covered
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        let (path, query) = split_path_and_query(url);
        self.sign(&borrowed, verb, &path, query.as_deref())
            .map_err(|error| error.to_string())
    }

    fn rfc9421(
        &self,
        headers: &[(String, String)],
        verb: &str,
        url: &str,
        components: &[&str],
    ) -> Result<crate::app::lib::request::Rfc9421Signature, String> {
        let mut request = crate::vendor::linzer::OutboundRequest::new(verb, url);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        crate::vendor::linzer::sign_rsa_v1_5_sha256_source(
            &self.keypair,
            Some(&self.key_id),
            &request,
            components,
            chrono::Utc::now().timestamp(),
            crate::vendor::linzer::DEFAULT_LABEL,
        )
        .map(|signature| crate::app::lib::request::Rfc9421Signature {
            signature: signature.signature,
            signature_input: signature.signature_input,
        })
        .map_err(|error| error.0)
    }
}

fn split_path_and_query(url: &str) -> (String, Option<String>) {
    let Ok(parsed) = crate::vendor::addressable_uri::Uri::parse_str(url) else {
        return (url.to_owned(), None);
    };
    let path = parsed.path();
    let path = if path.is_empty() {
        "/".to_owned()
    } else {
        path.to_owned()
    };
    (path, parsed.query().map(str::to_owned))
}

pub fn request_target(verb: &str, path: &str, query: Option<&str>) -> String {
    match query {
        None => format!("{verb} {path}"),
        Some(query) => format!("{verb} {path}?{query}"),
    }
}

fn merged_headers<'a>(
    signed_headers: &[(&'a str, String)],
    request_target: String,
) -> Vec<(&'a str, String)> {
    let mut merged: Vec<(&str, String)> = signed_headers.to_vec();
    if let Some(slot) = merged.iter_mut().find(|(key, _)| *key == REQUEST_TARGET) {
        slot.1 = request_target;
    } else {
        merged.push((REQUEST_TARGET, request_target));
    }
    merged
}

pub fn signing_string(
    signed_headers: &[(&str, String)],
    verb: &str,
    path: &str,
    query: Option<&str>,
) -> String {
    let merged = merged_headers(signed_headers, request_target(verb, path, query));
    merged
        .iter()
        .map(|(key, value)| format!("{}: {value}", ruby_string::downcase(key)))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn signature_header(key_id: &str, signature: &str, header_keys: &[&str]) -> String {
    let headers = ruby_string::downcase(&header_keys.join(" "));
    format!(
        "keyId=\"{key_id}\",algorithm=\"rsa-sha256\",headers=\"{headers}\",signature=\"{signature}\""
    )
}

pub fn sign(
    key_id: &str,
    signature: &str,
    signed_headers: &[(&str, String)],
    verb: &str,
    path: &str,
    query: Option<&str>,
) -> String {
    let merged = merged_headers(signed_headers, request_target(verb, path, query));
    let keys: Vec<&str> = merged.iter().map(|(key, _)| *key).collect();
    signature_header(key_id, signature, &keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::rsa::Rsa;
    use openssl::sign::Verifier;

    fn headers(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        pairs.iter().map(|(k, v)| (*k, (*v).to_owned())).collect()
    }

    #[test]
    fn request_target_with_and_without_query() {
        assert_eq!(request_target("post", "/inbox", None), "post /inbox");
        assert_eq!(
            request_target("post", "/inbox", Some("page=2")),
            "post /inbox?page=2"
        );
        assert_eq!(request_target("get", "/x", Some("")), "get /x?");
    }

    #[test]
    fn signing_string_downcases_keys_and_appends_request_target() {
        let h = headers(&[("Host", "example.com"), ("Date", "today")]);
        assert_eq!(
            signing_string(&h, "post", "/inbox", None),
            "host: example.com\ndate: today\n(request-target): post /inbox"
        );
    }

    #[test]
    fn signature_header_layout() {
        assert_eq!(
            signature_header(
                "https://key#main",
                "U0lH",
                &["host", "date", "(request-target)"]
            ),
            "keyId=\"https://key#main\",algorithm=\"rsa-sha256\",headers=\"host date (request-target)\",signature=\"U0lH\""
        );
    }

    #[test]
    fn sign_uses_merged_key_order() {
        let h = headers(&[("Host", "example.com")]);
        let out = sign("kid", "SIG", &h, "post", "/inbox", None);
        assert_eq!(
            out,
            "keyId=\"kid\",algorithm=\"rsa-sha256\",headers=\"host (request-target)\",signature=\"SIG\""
        );
    }

    #[test]
    fn a_preexisting_request_target_is_overwritten_in_place() {
        let h = headers(&[("(request-target)", "stale"), ("Host", "example.com")]);
        assert_eq!(
            signing_string(&h, "post", "/inbox", None),
            "(request-target): post /inbox\nhost: example.com"
        );
    }

    #[test]
    fn complete_signer_emits_a_verifiable_rsa_sha256_signature() {
        let keypair = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let public_key = PKey::public_key_from_pem(&keypair.public_key_to_pem().unwrap()).unwrap();
        let draft = HttpSignatureDraft::new(keypair, "https://local.example#main-key");
        let headers = headers(&[("Host", "remote.example"), ("Date", "today")]);

        let header = draft.sign(&headers, "post", "/inbox", None).unwrap();
        let encoded = header
            .strip_suffix('"')
            .unwrap()
            .rsplit_once("signature=\"")
            .unwrap()
            .1;
        let signature = crate::vendor::base64::strict_decode64(encoded).unwrap();
        let signed_string = signing_string(&headers, "post", "/inbox", None);

        let mut verifier = Verifier::new(MessageDigest::sha256(), &public_key).unwrap();
        verifier.update(signed_string.as_bytes()).unwrap();
        assert!(verifier.verify(&signature).unwrap());
        assert!(header.starts_with(
            "keyId=\"https://local.example#main-key\",algorithm=\"rsa-sha256\",headers=\"host date (request-target)\""
        ));
    }

    #[test]
    fn request_signer_signs_both_protocols_with_one_key() {
        use crate::app::lib::request::RequestSigning;

        let keypair = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let draft = HttpSignatureDraft::new(keypair, "https://local.example#main-key");
        let headers = vec![
            ("Host".to_owned(), "remote.example".to_owned()),
            (
                "Content-Digest".to_owned(),
                crate::app::lib::request::content_digest_header(b"payload"),
            ),
        ];

        let cavage = draft
            .cavage(&headers[..1], "post", "https://remote.example/inbox")
            .unwrap();
        assert!(cavage.contains("algorithm=\"rsa-sha256\""), "{cavage}");
        assert!(
            cavage.contains("headers=\"host (request-target)\""),
            "{cavage}"
        );

        let rfc9421 = draft
            .rfc9421(
                &headers,
                "post",
                "https://remote.example/inbox",
                &["@method", "@target-uri", "content-digest"],
            )
            .unwrap();
        assert!(
            rfc9421
                .signature_input
                .contains("\"@method\" \"@target-uri\" \"content-digest\""),
            "{}",
            rfc9421.signature_input
        );
        assert!(rfc9421
            .signature_input
            .contains("keyid=\"https://local.example#main-key\""));
        assert!(
            rfc9421.signature.starts_with("sig1=:"),
            "{}",
            rfc9421.signature
        );
    }
}
