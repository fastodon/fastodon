pub mod custom_emoji;
pub mod index;
pub mod new;

pub const OBJECT_NAME: &str = "custom_emoji";

pub const DOM_CLASS: &str = "custom_emoji";

pub const BATCH_OBJECT_NAME: &str = "form_custom_emoji_batch";

pub const FILTER_KEYS: [&str; 4] = ["local", "remote", "by_domain", "shortcode"];

/// `filter_hidden_fields`: `CustomEmojiFilter::KEYS - FILTER_FIELDS`.
pub const FILTER_HIDDEN_FIELDS: [&str; 2] = ["local", "remote"];

pub const IMAGE_MIME_TYPES: &str = "image/png,image/gif,image/webp";
