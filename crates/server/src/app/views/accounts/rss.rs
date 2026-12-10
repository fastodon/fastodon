use crate::vendor::rfc822::Timestamp;
use crate::vendor::ruby_string::is_blank;

pub struct Feed<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub link: &'a str,
    pub avatar_url: &'a str,
    pub generator: &'a str,
    pub statuses: &'a [Status<'a>],
}

pub struct Status<'a> {
    pub url: &'a str,
    pub created_at: i64,
    pub content: &'a str,
    pub sensitive: bool,
    pub media: &'a [Media<'a>],
    pub tags: &'a [&'a str],
}

pub struct Media<'a> {
    pub url: &'a str,
    /// `file.content_type`, nil for an attachment without one.
    pub content_type: Option<&'a str>,
    /// `file.size`, nil for an attachment without one.
    pub size: Option<i64>,
    pub kind: &'a str,
    pub description: Option<&'a str>,
    /// `full_asset_url` of the thumbnail, or of the file's small style without one.
    pub thumbnail_url: &'a str,
}

pub fn render(feed: &Feed<'_>) -> Result<String, crate::vendor::ox_dump::SyntaxError> {
    crate::app::lib::rss::build(|channel| {
        channel
            .title(feed.title)
            .description(feed.description)
            .link(feed.link)
            .image(feed.avatar_url, feed.title, feed.link);
        if let Some(status) = feed.statuses.first() {
            channel.last_build_date(Timestamp::utc(status.created_at));
        }
        channel.icon(feed.avatar_url).generator(feed.generator);
        for status in feed.statuses {
            channel.item(|item| {
                item.link(status.url)
                    .pub_date(Timestamp::utc(status.created_at))
                    .description(status.content);
                if let Some(media) = status.media.first().filter(|media| media.kind == "audio") {
                    item.enclosure(media.url, media.content_type, media.size);
                }
                for media in status.media {
                    item.media_content(media.url, media.content_type, media.size, |content| {
                        content
                            .medium(if media.kind == "gifv" {
                                "image"
                            } else {
                                media.kind
                            })
                            .rating(if status.sensitive {
                                "adult"
                            } else {
                                "nonadult"
                            });
                        if let Some(description) =
                            media.description.filter(|value| !is_blank(value))
                        {
                            content.description(description);
                        }
                        content.thumbnail(media.thumbnail_url);
                    });
                }
                for tag in status.tags {
                    item.category(tag);
                }
            });
        }
    })
}
