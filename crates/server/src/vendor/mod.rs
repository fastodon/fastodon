pub mod action_controller;
pub mod action_view;
pub mod active_model;
pub mod active_model_i18n;
pub mod active_record_encryption;
pub mod active_support_json;
pub mod addressable_host;
pub mod addressable_template;
pub mod addressable_uri;
pub mod base64;
pub mod bloom_fit;
pub use mastodon_core::case_folding;
pub mod cidr;
pub(crate) use mastodon_data::datetime_i18n_data;
pub mod devise;
pub mod distance_in_words;
pub mod doorkeeper;
pub mod fast_image;
pub use mastodon_core::hex;

/// `Xorcist.xor!(digest, Digest::SHA256.digest(value))`.
/// A `redis::Script` from a constant source, built (and its SHA1 computed) once per call site.
macro_rules! redis_script {
    ($source:expr) => {{
        static SCRIPT: std::sync::LazyLock<::redis::Script> =
            std::sync::LazyLock::new(|| ::redis::Script::new($source));
        &*SCRIPT
    }};
}
pub(crate) use redis_script;

/// `ActiveSupport::SecurityUtils.secure_compare`: equal bytes, compared in constant time.
pub fn secure_compare(left: impl AsRef<[u8]>, right: impl AsRef<[u8]>) -> bool {
    let (left, right) = (left.as_ref(), right.as_ref());
    left.len() == right.len() && openssl::memcmp::eq(left, right)
}

pub fn xor_sha256(digest: &mut [u8], value: &str) {
    for (slot, byte) in digest
        .iter_mut()
        .zip(openssl::sha::sha256(value.as_bytes()))
    {
        *slot ^= byte;
    }
}

/// `Digest::SHA256.hexdigest`.
pub fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    hex::lower(&openssl::sha::sha256(bytes.as_ref()))
}

/// `Digest::SHA256.base64digest`.
pub fn sha256_base64(bytes: impl AsRef<[u8]>) -> String {
    base64::strict_encode64(&openssl::sha::sha256(bytes.as_ref()))
}

pub mod html5_serialize;
pub mod html_entities;
pub(crate) mod html_entities_data;
pub mod html_parse;
pub mod i18n;
pub mod i18n_pluralization;
pub mod idna2003;
pub mod inline_svg;
pub mod json_ld;
pub mod kaminari;
pub mod key_generator;
pub mod link_header;
pub mod linzer;
pub mod marcel;
pub use mastodon_data::marcel_data;
pub mod message_encryptor;
pub mod message_verifier;
pub mod mime_types;
pub use mastodon_data::mime_types_data;
pub mod msgpack;
pub mod number_helper;
pub mod omniauth;
pub mod ox_dump;
pub mod ox_load;
pub use mastodon_core::posix;
pub(crate) use mastodon_data::params_wrapper_data;
pub mod psych;
pub mod public_suffix;
pub mod public_suffix_data;
pub mod rack;
pub mod rack_request;
pub mod rdf;
pub mod redcarpet;
pub mod redis_lock;
pub mod request_forgery_protection;
pub mod rfc822;
pub mod rotp;
pub mod rqrcode;
pub mod ruby_coerce;
pub mod ruby_csv;
pub mod ruby_date;
pub mod ruby_datetime;
pub mod ruby_file;
pub mod ruby_json;
pub mod ruby_marshal;
pub mod ruby_random;
pub use mastodon_core::ruby_string;
pub mod ruby_uri;
pub mod sanitize;
pub mod secure_random;
pub mod signed_global_id;
pub mod simple_form;
pub mod simple_navigation;
pub mod simpleidn;
pub mod starry;
pub mod stoplight;
pub mod uts58;
pub mod uts58_data;
pub mod vite_rails;
pub mod vite_ruby;
pub mod warden;
pub mod webauthn;
pub mod webpush;
pub mod xml;
