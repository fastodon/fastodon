use sqlx::PgPool;

use crate::app::lib::activitypub::tag_manager::{ConversationRef, Target, Uris};
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::error::AppResult;
use crate::models::account;
use crate::models::conversation::Conversation;

#[derive(Debug, Clone, Default)]
pub struct ContextPresenter {
    pub id: Option<String>,
    pub kind: Option<String>,
    pub attributed_to: Option<String>,
    pub first: Option<Collection>,
    pub object_type: Option<String>,
}

impl ContextPresenter {
    pub async fn from_conversation(
        pool: &PgPool,
        uris: &Uris,
        conversation: &Conversation,
    ) -> AppResult<Self> {
        let id = uris.uri_for(&Target::Conversation(ConversationRef {
            parent_account_id: conversation.parent_account_id,
            parent_status_id: conversation.parent_status_id,
            uri: conversation.uri.clone(),
        }));
        let attributed_to = match conversation.parent_account_id {
            Some(account_id) => account::find_by_id(pool, account_id)
                .await?
                .and_then(|account| {
                    uris.uri_for(&Target::Account(
                        crate::app::lib::inline_renderer::account_ref(&account),
                    ))
                }),
            None => None,
        };

        Ok(Self {
            id,
            attributed_to,
            ..Default::default()
        })
    }

    pub fn doc(&self) -> crate::app::serializers::ap_serializer::Doc {
        crate::app::serializers::ap_serializer::context(
            &crate::app::serializers::ap_serializer::Context {
                id: self.id.clone(),
                attributed_to: self.attributed_to.clone(),
                first: self.first.clone(),
            },
        )
    }
}
