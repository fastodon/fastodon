use crate::models::status::StatusRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Option {
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaAttachment {
    pub id: i64,
    pub description: std::option::Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    pub status: StatusRow,
    pub detected_source_language: std::option::Option<String>,
    pub language: std::option::Option<String>,
    pub provider: std::option::Option<String>,
    pub content: String,
    pub spoiler_text: String,
    pub poll_options: Vec<Option>,
    pub media_attachments: Vec<MediaAttachment>,
}

impl Translation {
    pub fn to_rest(&self) -> crate::app::serializers::rest_serializer::Translation {
        crate::app::serializers::rest_serializer::Translation {
            detected_source_language: self.detected_source_language.clone(),
            language: self.language.clone(),
            provider: self.provider.clone(),
            spoiler_text: self.spoiler_text.clone(),
            content: self.content.clone(),
            poll: self.status.poll_id.map(|id| {
                crate::app::serializers::rest_serializer::TranslationPoll {
                    id: id.to_string(),
                    option_titles: self
                        .poll_options
                        .iter()
                        .map(|option| option.title.clone())
                        .collect(),
                }
            }),
            media_attachments: self
                .media_attachments
                .iter()
                .map(
                    |media| crate::app::serializers::rest_serializer::TranslationMedia {
                        id: media.id,
                        description: media.description.clone(),
                    },
                )
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;

    use super::*;

    fn status(poll_id: std::option::Option<i64>) -> StatusRow {
        let time = DateTime::from_timestamp(1_700_000_000, 0)
            .unwrap()
            .naive_utc();
        StatusRow {
            id: 1,
            account_id: 2,
            application_id: None,
            conversation_id: None,
            created_at: time,
            deleted_at: None,
            edited_at: None,
            in_reply_to_account_id: None,
            in_reply_to_id: None,
            language: Some("en".to_owned()),
            local: Some(true),
            ordered_media_attachment_ids: None,
            poll_id,
            quote_approval_policy: 0,
            reblog_of_id: None,
            reply: false,
            sensitive: false,
            spoiler_text: String::new(),
            text: String::new(),
            trendable: None,
            updated_at: time,
            uri: None,
            url: None,
            visibility: 0,
        }
    }

    #[test]
    fn rest_conversion_derives_poll_id_and_nested_models() {
        let model = Translation {
            status: status(Some(5)),
            detected_source_language: Some("en".to_owned()),
            language: Some("de".to_owned()),
            provider: Some("DeepL".to_owned()),
            content: "Inhalt".to_owned(),
            spoiler_text: "Warnung".to_owned(),
            poll_options: vec![Option {
                title: "Ja".to_owned(),
            }],
            media_attachments: vec![MediaAttachment {
                id: 7,
                description: Some("Katze".to_owned()),
            }],
        };
        let rest = model.to_rest();
        assert_eq!(rest.poll.as_ref().unwrap().id, "5");
        assert_eq!(rest.poll.as_ref().unwrap().option_titles, ["Ja"]);
        assert_eq!(rest.media_attachments[0].id, 7);
        assert_eq!(
            rest.media_attachments[0].description.as_deref(),
            Some("Katze")
        );
    }
}
