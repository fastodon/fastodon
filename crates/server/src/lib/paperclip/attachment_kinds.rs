pub const ATTACHMENT_KINDS: [(&str, &str, &str, &str); 9] = [
    ("Account", "avatar", "accounts", "avatars"),
    ("Account", "header", "accounts", "headers"),
    ("Backup", "dump", "backups", "dumps"),
    ("CustomEmoji", "image", "custom_emojis", "images"),
    ("MediaAttachment", "file", "media_attachments", "files"),
    (
        "MediaAttachment",
        "thumbnail",
        "media_attachments",
        "thumbnails",
    ),
    ("PreviewCard", "image", "preview_cards", "images"),
    (
        "PreviewCardProvider",
        "icon",
        "preview_card_providers",
        "icons",
    ),
    ("SiteUpload", "file", "site_uploads", "files"),
];
