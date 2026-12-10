pub const PLAYER_HEIGHT: i64 = 380;
pub const PLAYER_WIDTH: i64 = 670;

/// `#media_player_card_type` of a status's attachment types: a player card when any is
/// `playable_media_format?` (video, gifv or audio).
pub fn media_player_card_type<'a>(media_types: impl IntoIterator<Item = &'a str>) -> &'static str {
    if media_types
        .into_iter()
        .any(|media_type| matches!(media_type, "video" | "gifv" | "audio"))
    {
        "player"
    } else {
        "summary_large_image"
    }
}
