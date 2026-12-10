use chrono::Utc;
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::models::custom_emoji::{CustomEmojiRow, NewCustomEmoji};
use mastodon::models::form::custom_emoji_batch::CustomEmojiBatch;
use mastodon::support::paperclip::attachment::Options;
use mastodon::support::paperclip::storage::Backend;
use redis::AsyncCommands;
use sqlx::PgPool;

const CATEGORY_ID: i64 = 9_678_000_001;
const ADMIN_ACCOUNT_ID: i64 = 9_678_000_002;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query(
        "DELETE FROM admin_action_logs WHERE target_type='CustomEmoji' AND human_identifier LIKE 'emoji_persistence_%'",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE shortcode LIKE 'emoji_persistence_%'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM custom_emoji_categories WHERE id = $1")
        .bind(CATEGORY_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query(
        "DELETE FROM custom_emoji_categories WHERE name='emoji-persistence-created-category'",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ADMIN_ACCOUNT_ID)
        .execute(pool)
        .await;
}

fn emoji(shortcode: &str, domain: Option<&str>) -> NewCustomEmoji {
    NewCustomEmoji {
        shortcode: shortcode.to_owned(),
        domain: domain.map(str::to_owned),
        category_id: None,
        disabled: false,
        visible_in_picker: true,
        image_content_type: Some("image/png".to_owned()),
        image_file_name: Some(format!("{shortcode}.png")),
        image_file_size: Some(100),
        image_remote_url: Some(format!("https://assets.example/{shortcode}.png")),
        image_storage_schema_version: None,
        image_updated_at: Some(Utc::now().naive_utc()),
        uri: None,
    }
}

#[tokio::test]
async fn scopes_lookup_validation_and_copy_are_wired() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'emoji-persistence-admin',now(),now())",
    )
    .bind(ADMIN_ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();

    let local_key = "cache:emoji:emoji_persistence_local";
    let _: Result<(), _> = redis.set(local_key, "stale").await;

    let local = CustomEmojiRow::create(&pool, &mut redis, emoji("emoji_persistence_local", None))
        .await
        .unwrap();
    assert!(
        !redis.exists::<_, bool>(local_key).await.unwrap(),
        "create must drop the entity-cache key"
    );
    let remote = CustomEmojiRow::create(
        &pool,
        &mut redis,
        emoji("emoji_persistence_remote", Some(" Sub.Example.COM ")),
    )
    .await
    .unwrap();
    assert_eq!(remote.domain.as_deref(), Some("sub.example.com"));

    let from_text = CustomEmojiRow::from_text(
        &pool,
        &mut redis,
        ":emoji_persistence_remote: :missing:",
        Some("sub.example.com"),
    )
    .await
    .unwrap();
    assert!(
        !redis
            .exists::<_, bool>("cache:emoji:missing:sub.example.com")
            .await
            .unwrap(),
        "a shortcode that resolves to nothing must not be cached"
    );
    assert_eq!(
        from_text.iter().map(|emoji| emoji.id).collect::<Vec<_>>(),
        [remote.id]
    );
    assert!(CustomEmojiRow::listed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|emoji| emoji.id == local.id));
    assert!(
        CustomEmojiRow::by_domain_and_subdomains(&pool, "example.com")
            .await
            .unwrap()
            .iter()
            .any(|emoji| emoji.id == remote.id)
    );
    assert!(CustomEmojiRow::search(&pool, "persistence_remote")
        .await
        .unwrap()
        .iter()
        .any(|emoji| emoji.id == remote.id));

    let duplicate =
        CustomEmojiRow::create(&pool, &mut redis, emoji("emoji_persistence_local", None))
            .await
            .unwrap_err();
    assert!(duplicate.to_string().contains("already been taken"));

    let root = tempfile::tempdir().unwrap();
    let env: Env = [(
        "PAPERCLIP_ROOT_PATH".to_owned(),
        root.path().to_string_lossy().into_owned(),
    )]
    .into_iter()
    .collect();
    let options: Options = paperclip::resolve(&env, RailsEnv::Test, "/srv/mastodon");
    let store = Backend::Filesystem;

    let source_key = remote
        .image_attachment()
        .path(&options, None)
        .unwrap()
        .expect("the remote emoji has a stored file name");
    let png = std::fs::read(
        std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .join("crates/server/tests/fixtures/files/600x400.png"),
    )
    .unwrap();
    store
        .put(&source_key, png.clone(), Some("image/png"))
        .await
        .unwrap();

    let storage = Storage {
        options: &options,
        store: &store,
    };
    CustomEmojiBatch {
        action: Some("copy".to_owned()),
        current_account_id: Some(ADMIN_ACCOUNT_ID),
        custom_emoji_ids: vec![remote.id],
        ..CustomEmojiBatch::default()
    }
    .save(&pool, &mut redis, &storage, |_, permission| {
        assert_eq!(permission, "copy");
        Ok(())
    })
    .await
    .unwrap();
    let copied = remote.local_counterpart(&pool).await.unwrap().unwrap();
    assert!(copied.is_local());
    assert_eq!(copied.shortcode, remote.shortcode);
    assert_eq!(
        remote.local_counterpart(&pool).await.unwrap().unwrap().id,
        copied.id
    );
    let copied_key = copied
        .image_attachment()
        .path(&options, None)
        .unwrap()
        .expect("the copy has a file name");
    assert_ne!(copied_key, source_key);
    assert_eq!(std::fs::read(&copied_key).unwrap(), png);
    assert_ne!(copied.image_file_name, remote.image_file_name);
    assert_eq!(copied.image_remote_url, None);
    let static_key = copied
        .image_attachment()
        .path(&options, Some("static"))
        .unwrap()
        .expect("static path");
    assert!(std::path::Path::new(&static_key).exists(), "{static_key}");

    sqlx::query(
        "INSERT INTO custom_emoji_categories \
         (id, name, featured_emoji_id, created_at, updated_at) \
         VALUES ($1, 'emoji-persistence-category', $2, now(), now())",
    )
    .bind(CATEGORY_ID)
    .bind(local.id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE custom_emojis SET category_id = $1 WHERE id = $2")
        .bind(CATEGORY_ID)
        .bind(local.id)
        .execute(&pool)
        .await
        .unwrap();
    let local = CustomEmojiRow::find(&pool, local.id).await.unwrap();
    assert!(local.featured(&pool).await.unwrap());

    for (action, expected_visible, expected_disabled) in [
        ("unlist", false, false),
        ("list", true, false),
        ("disable", true, true),
        ("enable", true, false),
    ] {
        CustomEmojiBatch {
            action: Some(action.to_owned()),
            current_account_id: Some(ADMIN_ACCOUNT_ID),
            custom_emoji_ids: vec![local.id],
            ..CustomEmojiBatch::default()
        }
        .save(&pool, &mut redis, &storage, |_, _| Ok(()))
        .await
        .unwrap();
        let changed = CustomEmojiRow::find(&pool, local.id).await.unwrap();
        assert_eq!(changed.visible_in_picker, expected_visible);
        assert_eq!(changed.disabled, expected_disabled);
    }
    CustomEmojiBatch {
        action: Some("update".to_owned()),
        current_account_id: Some(ADMIN_ACCOUNT_ID),
        category_name: Some("emoji-persistence-created-category".to_owned()),
        custom_emoji_ids: vec![copied.id],
        ..CustomEmojiBatch::default()
    }
    .save(&pool, &mut redis, &storage, |_, permission| {
        assert_eq!(permission, "update");
        Ok(())
    })
    .await
    .unwrap();
    assert!(CustomEmojiRow::find(&pool, copied.id)
        .await
        .unwrap()
        .category_id
        .is_some());
    CustomEmojiBatch {
        action: Some("delete".to_owned()),
        current_account_id: Some(ADMIN_ACCOUNT_ID),
        custom_emoji_ids: vec![copied.id],
        ..CustomEmojiBatch::default()
    }
    .save(&pool, &mut redis, &storage, |_, permission| {
        assert_eq!(permission, "destroy");
        Ok(())
    })
    .await
    .unwrap();
    assert!(CustomEmojiRow::find(&pool, copied.id).await.is_err());
    assert!(!std::path::Path::new(&copied_key).exists());

    cleanup(&pool).await;
}
