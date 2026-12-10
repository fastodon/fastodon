use mastodon::config::cache;
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::models::site_upload::{self, SiteUpload};
use mastodon::support::paperclip::attachment::Options;
use sqlx::PgPool;

const THUMBNAIL: i64 = 9_642_001;
const MASCOT: i64 = 9_642_002;

fn mine() -> Vec<i64> {
    vec![THUMBNAIL, MASCOT]
}

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM site_uploads WHERE id = ANY($1)")
        .bind(mine())
        .execute(pool)
        .await;
}

#[tokio::test]
async fn reads_uploads_by_var_and_builds_their_style_urls() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    let _ = cache::delete(&mut redis, &site_upload::cache_key("thumbnail")).await;
    let _ = cache::delete(&mut redis, &site_upload::cache_key("mascot")).await;
    let _ = cache::delete(&mut redis, &site_upload::cache_key("favicon")).await;

    sqlx::query(
        "INSERT INTO site_uploads \
         (id, var, file_file_name, file_content_type, file_file_size, file_updated_at, \
          meta, blurhash, created_at, updated_at) \
         VALUES ($1, 'thumbnail', 'preview.png', 'image/png', 4242, \
                 '2024-05-06 07:08:09', '{\"width\":1200,\"height\":630}', 'U00000', \
                 now(), now())",
    )
    .bind(THUMBNAIL)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO site_uploads (id, var, created_at, updated_at) \
         VALUES ($1, 'mascot', now(), now())",
    )
    .bind(MASCOT)
    .execute(&pool)
    .await
    .unwrap();

    let thumbnail = SiteUpload::find_by_var(&pool, "thumbnail")
        .await
        .unwrap()
        .expect("the thumbnail row");
    assert_eq!(thumbnail.id, THUMBNAIL);
    assert_eq!(thumbnail.width(), Some(1200));
    assert_eq!(thumbnail.height(), Some(630));
    assert_eq!(thumbnail.blurhash.as_deref(), Some("U00000"));
    assert_eq!(thumbnail.cache_key(), "site_uploads/thumbnail");

    assert!(SiteUpload::find_by_var(&pool, "favicon")
        .await
        .unwrap()
        .is_none());

    let env: Env = [("S3_ENABLED".to_owned(), "false".to_owned())]
        .into_iter()
        .collect();
    let options: Options = paperclip::resolve(&env, RailsEnv::Test, "/srv/mastodon");

    assert_eq!(
        thumbnail.file_url(&options, Some("original")),
        "/system/site_uploads/files/009/642/001/original/preview.png"
    );
    assert_eq!(
        thumbnail.file_url(&options, Some("@2x")),
        "/system/site_uploads/files/009/642/001/@2x/preview.png"
    );

    let mascot = SiteUpload::find_by_var(&pool, "mascot")
        .await
        .unwrap()
        .expect("the mascot row");
    assert_eq!(mascot.width(), None);
    assert!(mascot.file_attachment().styles.is_empty());

    let cached = SiteUpload::cached_by_var(&pool, &mut redis, "thumbnail")
        .await
        .unwrap()
        .expect("the cached thumbnail");
    assert_eq!(cached, thumbnail);

    cleanup(&pool).await;

    assert_eq!(
        SiteUpload::cached_by_var(&pool, &mut redis, "thumbnail")
            .await
            .unwrap(),
        Some(thumbnail),
        "the cache still answers after the row is gone"
    );
    assert_eq!(
        SiteUpload::cached_by_var(&pool, &mut redis, "favicon")
            .await
            .unwrap(),
        None,
        "a missing upload caches as a miss"
    );

    let _ = cache::delete(&mut redis, &site_upload::cache_key("thumbnail")).await;
    let _ = cache::delete(&mut redis, &site_upload::cache_key("mascot")).await;
    let _ = cache::delete(&mut redis, &site_upload::cache_key("favicon")).await;
}
