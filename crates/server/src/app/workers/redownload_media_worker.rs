use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

use crate::app::lib::request::Environment;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::concerns::remotable::{Error, Fetch};
use crate::models::media_attachment::MediaAttachmentRow;

pub async fn perform(
    pool: &PgPool,
    storage: &Storage<'_>,
    media_attachment_id: i64,
    date: &str,
    environment: &Environment,
    binaries: &crate::models::media_attachment::Binaries,
) -> AppResult<Result<(), Error>> {
    let Some(mut media_attachment) =
        MediaAttachmentRow::find_by_id(pool, media_attachment_id).await?
    else {
        return Ok(Ok(()));
    };

    if is_blank(&media_attachment.remote_url) {
        return Ok(Ok(()));
    }

    let downloaded = media_attachment
        .download_file(
            pool,
            storage,
            Fetch {
                date,
                environment,
                signer: None,
            },
            binaries,
        )
        .await?;
    if let Err(error) = downloaded {
        return Ok(Err(error));
    }

    media_attachment
        .download_thumbnail(
            pool,
            storage,
            Fetch {
                date,
                environment,
                signer: None,
            },
            binaries,
        )
        .await?;

    Ok(Ok(()))
}
