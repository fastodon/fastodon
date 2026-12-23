use crate::app::lib::inline_renderer::{status_ref, Renderer};
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::app::serializers::ap_serializer;
use crate::app::services::remove_status_service::{self, Context, Options};
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::StatusRow;
use crate::vendor::ruby_json::truthy;

pub fn options_from(options: Option<&serde_json::Value>) -> Options {
    let Some(options) = options.and_then(serde_json::Value::as_object) else {
        return Options::default();
    };
    let flag = |name: &str| options.get(name).is_some_and(truthy);
    Options {
        redraft: flag("redraft"),
        immediate: flag("immediate"),
        preserve: flag("preserve"),
        original_removed: flag("original_removed"),
        skip_streaming: flag("skip_streaming"),
    }
}

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    renderer: &Renderer,
    payloads: &PayloadContext<'_>,
    status_id: i64,
    options: &Options,
) -> AppResult<()> {
    let Some(mut status) = StatusRow::find_by_id(context.pool, status_id).await? else {
        return Ok(());
    };
    let author = crate::models::account::find(context.pool, status.account_id).await?;
    let doc = ap_serializer::delete_note(
        &renderer.ctx,
        &ap_serializer::DeleteNote {
            status: status_ref(&status, &author, None),
            created_at_date: status.created_at.format("%Y-%m-%d").to_string(),
        },
    );
    let remote_payload =
        ap_hydrate::sign(context.pool, renderer, payloads, &doc, &author, true, None).await?;

    let revocation = crate::app::services::revoke_quote_service::Revocation::of_status(
        context.pool,
        renderer,
        payloads,
        status.id,
    )
    .await?;

    remove_status_service::call(
        context,
        storage,
        &mut status,
        options,
        |_| Some(remote_payload.clone()),
        revocation,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_absent_hash_leaves_every_flag_unset() {
        let options = options_from(None);
        assert!(!options.redraft);
        assert!(!options.immediate);
        assert!(!options.preserve);
        assert!(!options.original_removed);
        assert!(!options.skip_streaming);
    }

    #[test]
    fn only_nil_and_false_are_falsey() {
        let raw =
            json!({ "redraft": 0, "immediate": false, "preserve": null, "skip_streaming": "" });
        let options = options_from(Some(&raw));
        assert!(options.redraft);
        assert!(!options.immediate);
        assert!(!options.preserve);
        assert!(options.skip_streaming);
    }
}
