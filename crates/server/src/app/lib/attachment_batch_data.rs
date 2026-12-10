pub const NULLABLE_ATTRIBUTES: [&str; 6] = [
    "file_name",
    "content_type",
    "file_size",
    "fingerprint",
    "created_at",
    "updated_at",
];

pub const BASE_STYLES: [&str; 1] = ["original"];

pub struct AttachedClass {
    pub name: &'static str,
    pub table: &'static str,
    pub attachment_names: &'static [&'static str],
    pub nullified_attributes: &'static [&'static str],
}

pub const ATTACHED_CLASSES: [AttachedClass; 7] = [
    AttachedClass {
        name: "Account",
        table: "accounts",
        attachment_names: &["avatar", "header"],
        nullified_attributes: &[
            "avatar_file_name",
            "avatar_content_type",
            "avatar_file_size",
            "avatar_updated_at",
            "header_file_name",
            "header_content_type",
            "header_file_size",
            "header_updated_at",
        ],
    },
    AttachedClass {
        name: "Backup",
        table: "backups",
        attachment_names: &["dump"],
        nullified_attributes: &[
            "dump_file_name",
            "dump_content_type",
            "dump_file_size",
            "dump_updated_at",
        ],
    },
    AttachedClass {
        name: "CustomEmoji",
        table: "custom_emojis",
        attachment_names: &["image"],
        nullified_attributes: &[
            "image_file_name",
            "image_content_type",
            "image_file_size",
            "image_updated_at",
        ],
    },
    AttachedClass {
        name: "MediaAttachment",
        table: "media_attachments",
        attachment_names: &["file", "thumbnail"],
        nullified_attributes: &[
            "file_file_name",
            "file_content_type",
            "file_file_size",
            "file_updated_at",
            "thumbnail_file_name",
            "thumbnail_content_type",
            "thumbnail_file_size",
            "thumbnail_updated_at",
        ],
    },
    AttachedClass {
        name: "PreviewCard",
        table: "preview_cards",
        attachment_names: &["image"],
        nullified_attributes: &[
            "image_file_name",
            "image_content_type",
            "image_file_size",
            "image_updated_at",
        ],
    },
    AttachedClass {
        name: "PreviewCardProvider",
        table: "preview_card_providers",
        attachment_names: &["icon"],
        nullified_attributes: &[
            "icon_file_name",
            "icon_content_type",
            "icon_file_size",
            "icon_updated_at",
        ],
    },
    AttachedClass {
        name: "SiteUpload",
        table: "site_uploads",
        attachment_names: &["file"],
        nullified_attributes: &[
            "file_file_name",
            "file_content_type",
            "file_file_size",
            "file_updated_at",
        ],
    },
];
