use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::Utc;
use mastodon::error::AppError;
use mastodon::models::preview_card::{
    ImageAttachment, LinkType, NewPreviewCard, PreviewCard, PreviewCardProvider, Type,
};
use mastodon::models::preview_card_provider::ValidationError;
use mastodon::models::preview_card_trend::PreviewCardTrend;
use mastodon::models::trends::{
    preview_card_batch, preview_card_filter, preview_card_provider_batch,
    preview_card_provider_filter,
};
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_673_000_001;
const STATUS_ID: i64 = 9_673_000_002;
const URL_PREFIX: &str = "https://preview.card.persistence.example/";

async fn cleanup(pool: &PgPool) {
    let card_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM preview_cards WHERE url LIKE $1")
        .bind(format!("{URL_PREFIX}%"))
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let _ = sqlx::query("DELETE FROM preview_cards_statuses WHERE preview_card_id = ANY($1)")
        .bind(&card_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_card_trends WHERE preview_card_id = ANY($1)")
        .bind(&card_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id = ANY($1)")
        .bind(&card_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query(
        "DELETE FROM preview_card_providers \
         WHERE domain IN ('preview.card.persistence.example', \
                          'card.persistence.example', 'persistence.example')",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn preview_card_full_model_surface_is_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'preview-card-persistence-author', now(), now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_card_providers \
         (domain, trendable, reviewed_at, created_at, updated_at) \
         VALUES ('persistence.example', false, now(), now(), now()), \
                ('card.persistence.example', true, now(), now(), now())",
    )
    .execute(&pool)
    .await
    .unwrap();

    let matched =
        PreviewCardProvider::matching_domain(&pool, Some("preview.card.persistence.example"))
            .await
            .unwrap()
            .unwrap();
    assert_eq!(matched.domain, "card.persistence.example");
    assert!(matched.trendable.unwrap());

    let now = Utc::now().naive_utc();
    let mut new = NewPreviewCard::link(format!("{URL_PREFIX}article"));
    new.title = "Article".to_owned();
    new.description = "Description".to_owned();
    new.link_type = Some(LinkType::Article);
    new.provider_name = "Provider".to_owned();
    new.author_name = "Author".to_owned();
    new.author_url = "https://author.example/".to_owned();
    new.author_account_id = Some(ACCOUNT_ID);
    new.image_description = "Alt text".to_owned();
    new.image = Some(ImageAttachment {
        file_name: "image.png".to_owned(),
        content_type: "image/png".to_owned(),
        file_size: 1234,
        storage_schema_version: Some(1),
        updated_at: Some(now),
        blurhash: Some("LEHV6nWB2yk8pyo0adR*.7kCMdnj".to_owned()),
        dimensions: Some((640, 360)),
    });

    let card = PreviewCard::create(&pool, new).await.unwrap();
    assert_eq!(card.card_type(), Some(Type::Link));
    assert_eq!(card.link_type(), Some(LinkType::Article));
    assert_eq!((card.width, card.height), (640, 360));
    assert!(card.is_appropriate_for_trends());
    assert!(!card.is_missing_image());
    assert_eq!(card.authors().len(), 1);
    assert_eq!(card.authors()[0].account_id, Some(ACCOUNT_ID));
    assert_eq!(
        card.provider(&pool).await.unwrap().unwrap().domain,
        "card.persistence.example"
    );
    assert_eq!(card.is_trendable(&pool).await.unwrap(), Some(true));
    assert!(!card.requires_review(&pool).await.unwrap());
    assert_eq!(
        card.history().get(Utc::now()).uses_key(),
        format!(
            "activity:links:{}:{}",
            card.id,
            Utc::now()
                .date_naive()
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp()
        )
    );

    let cached_ids: Vec<i64> = PreviewCard::cached(&pool)
        .await
        .unwrap()
        .into_iter()
        .map(|card| card.id)
        .collect();
    assert!(cached_ids.contains(&card.id));

    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
         VALUES ($1, $2, '', now(), now())",
    )
    .bind(STATUS_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards_statuses (status_id, preview_card_id, url) \
         VALUES ($1, $2, $3)",
    )
    .bind(STATUS_ID)
    .bind(card.id)
    .bind(&card.url)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(card.status_ids(&pool).await.unwrap(), [STATUS_ID]);

    let duplicate = PreviewCard::create(&pool, NewPreviewCard::link(card.url.clone()))
        .await
        .unwrap_err();
    assert!(
        matches!(duplicate, AppError::Validation(message) if message.contains("already been taken"))
    );

    let mut optional = NewPreviewCard::link(format!("{URL_PREFIX}optional"));
    optional.image = Some(ImageAttachment {
        file_name: "bad.exe".to_owned(),
        content_type: "application/octet-stream".to_owned(),
        file_size: 10,
        storage_schema_version: None,
        updated_at: None,
        blurhash: None,
        dimensions: Some((10, 10)),
    });
    let optional = PreviewCard::create_with_optional_image(&pool, optional)
        .await
        .unwrap();
    assert!(optional.image_file_name.is_none());

    let lower = PreviewCardTrend::create(&pool, card.id, false, Some("en"), 123, 5.0)
        .await
        .unwrap();
    let higher = PreviewCardTrend::create(&pool, optional.id, true, Some("en"), 456, 10.0)
        .await
        .unwrap();
    assert_eq!(card.trend(&pool).await.unwrap(), Some(lower.clone()));
    assert_eq!(lower.preview_card(&pool).await.unwrap().id, card.id);
    assert!(PreviewCardTrend::allowed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|trend| trend.id == higher.id));
    assert!(PreviewCardTrend::not_allowed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|trend| trend.id == lower.id));
    let ranked = PreviewCardTrend::by_rank(&pool).await.unwrap();
    assert!(
        ranked.iter().position(|trend| trend.id == higher.id)
            < ranked.iter().position(|trend| trend.id == lower.id)
    );
    assert!(PreviewCardTrend::ranked_below(&pool, 200)
        .await
        .unwrap()
        .iter()
        .any(|trend| trend.id == lower.id));
    assert!(PreviewCardTrend::locales(&pool)
        .await
        .unwrap()
        .contains(&Some("en".to_owned())));
    PreviewCardTrend::recalculate_ordered_rank(&pool)
        .await
        .unwrap();
    let higher = PreviewCardTrend::find(&pool, higher.id).await.unwrap();
    let lower = PreviewCardTrend::find(&pool, lower.id).await.unwrap();
    assert!(higher.rank < lower.rank);
    let lower = lower.update_allowed(&pool, true).await.unwrap();
    assert!(lower.allowed);

    let rows = preview_card_filter::results(
        &pool,
        &HashMap::from([
            ("trending".to_owned(), "allowed".to_owned()),
            ("locale".to_owned(), "en".to_owned()),
            ("page".to_owned(), "2".to_owned()),
        ]),
    )
    .await
    .unwrap();
    assert!(
        rows.iter().position(|row| row.id == optional.id)
            < rows.iter().position(|row| row.id == card.id)
    );
    assert!(matches!(
        preview_card_filter::results(
            &pool,
            &HashMap::from([("missing".to_owned(), "yes".to_owned())])
        )
        .await,
        Err(preview_card_filter::Error::UnknownFilter(key)) if key == "missing"
    ));

    let authorizations = AtomicUsize::new(0);
    let card_ids = vec![card.id, optional.id];
    preview_card_batch::PreviewCardBatch {
        preview_card_ids: card_ids.clone(),
        action: Some("approve".to_owned()),
        current_account_id: Some(ACCOUNT_ID),
        precision: None,
    }
    .save(
        &pool,
        |_| {
            authorizations.fetch_add(1, Ordering::Relaxed);
            Ok(())
        },
        |_| Ok(()),
    )
    .await
    .unwrap();
    assert_eq!(authorizations.load(Ordering::Relaxed), 2);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM preview_cards WHERE id=ANY($1) AND trendable=TRUE"
        )
        .bind(&card_ids)
        .fetch_one(&pool)
        .await
        .unwrap(),
        2
    );
    preview_card_batch::PreviewCardBatch {
        preview_card_ids: card_ids.clone(),
        action: Some("reject_providers".to_owned()),
        current_account_id: Some(ACCOUNT_ID),
        precision: Some("domain".to_owned()),
    }
    .save(&pool, |_| Ok(()), |_| Ok(()))
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM preview_cards WHERE id=ANY($1) AND trendable IS NULL"
        )
        .bind(&card_ids)
        .fetch_one(&pool)
        .await
        .unwrap(),
        2
    );
    let matched =
        PreviewCardProvider::matching_domain(&pool, Some("preview.card.persistence.example"))
            .await
            .unwrap()
            .unwrap();
    assert_eq!(matched.trendable, Some(false));
    assert!(matched.reviewed_at.is_some());

    preview_card_provider_batch::PreviewCardProviderBatch {
        preview_card_provider_ids: vec![matched.id],
        action: Some("approve".to_owned()),
        current_account_id: Some(ACCOUNT_ID),
    }
    .save(&pool, |_| Ok(()))
    .await
    .unwrap();
    let approved = preview_card_provider_filter::results(
        &pool,
        &HashMap::from([("status".to_owned(), "approved".to_owned())]),
    )
    .await
    .unwrap();
    assert!(approved.iter().any(|provider| provider.id == matched.id));
    sqlx::query("UPDATE preview_card_providers SET trendable=NULL,reviewed_at=NULL WHERE id=$1")
        .bind(matched.id)
        .execute(&pool)
        .await
        .unwrap();
    let pending = preview_card_provider_filter::results(
        &pool,
        &HashMap::from([("status".to_owned(), "pending_review".to_owned())]),
    )
    .await
    .unwrap();
    assert!(pending.iter().any(|provider| provider.id == matched.id));
    assert!(matches!(
        preview_card_provider_filter::results(
            &pool,
            &HashMap::from([("status".to_owned(), "other".to_owned())])
        )
        .await,
        Err(preview_card_provider_filter::Error::UnknownStatus(value)) if value == "other"
    ));
    assert!(matches!(
        PreviewCardProvider::create(&pool, "card.persistence.example")
            .await
            .unwrap(),
        Err(ValidationError::DomainTaken)
    ));
    assert!(matches!(
        PreviewCardProvider::create(&pool, "bad domain")
            .await
            .unwrap(),
        Err(ValidationError::DomainInvalid)
    ));
    assert_eq!(
        PreviewCardProvider::validate_icon(Some("text/plain"), Some(1_048_576)),
        [
            ValidationError::IconContentType,
            ValidationError::IconFileSize
        ]
    );
    lower.destroy(&pool).await.unwrap();
    assert!(card.trend(&pool).await.unwrap().is_none());

    let bad_url =
        PreviewCard::create_with_optional_image(&pool, NewPreviewCard::link("javascript:alert(1)"))
            .await
            .unwrap_err();
    assert!(matches!(bad_url, AppError::Validation(_)));

    cleanup(&pool).await;
}

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use mastodon::app::lib::request::{Environment, Transport};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::models::concerns::remotable::Fetch;
use mastodon::support::paperclip::attachment::Options;
use mastodon::support::paperclip::storage::Backend;
use mastodon::vendor::cidr::Cidr;

fn serve(responses: Vec<Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for response in responses {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let _ = socket.write_all(&response);
            let _ = socket.flush();
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn respond(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    response.extend_from_slice(body);
    response
}

fn fetch_environment() -> Environment {
    Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions: vec![Cidr::parse("127.0.0.0/8").expect("cidr")],
    }
}

fn fetch() -> Fetch<'static> {
    Fetch {
        date: "Wed, 21 Oct 2015 07:28:00 GMT",
        environment: Box::leak(Box::new(fetch_environment())),
        signer: None,
    }
}

const IMAGE_URL_PREFIX: &str = "https://preview.card.image.example/";

async fn cleanup_images(pool: &PgPool) {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM preview_cards WHERE url LIKE $1")
        .bind(format!("{IMAGE_URL_PREFIX}%"))
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let _ = sqlx::query("DELETE FROM preview_cards_statuses WHERE preview_card_id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn the_remote_image_is_downloaded_processed_stored_and_cleared() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup_images(&pool).await;

    let root = tempfile::tempdir().unwrap();
    let env: Env = [(
        "PAPERCLIP_ROOT_PATH".to_owned(),
        root.path().to_string_lossy().into_owned(),
    )]
    .into_iter()
    .collect();
    let options: Options = paperclip::resolve(&env, RailsEnv::Test, "/srv/mastodon");
    let store = Backend::Filesystem;
    let storage = Storage {
        options: &options,
        store: &store,
    };

    let png = std::fs::read(
        std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .join("crates/server/tests/fixtures/files/600x400.png"),
    )
    .unwrap();

    let card = PreviewCard::create(
        &pool,
        NewPreviewCard::link(format!("{IMAGE_URL_PREFIX}remote")),
    )
    .await
    .unwrap();

    let base = serve(vec![respond("200 OK", "image/png", &png)]);
    let card = card
        .download_image(&pool, Some(&format!("{base}/pic.png")), &storage, fetch())
        .await
        .unwrap();
    assert_eq!(card.image_content_type.as_deref(), Some("image/png"));
    let stored_name = card.image_file_name.clone().expect("a stored file name");
    assert!(stored_name.ends_with(".png"), "{stored_name}");
    assert_ne!(stored_name, "pic.png");
    assert!(card.blurhash.is_some(), "the blurhash transcoder ran");
    assert!(card.width > 0 && card.height > 0);
    assert!(!card.is_missing_image());

    let key = card
        .image_attachment()
        .path(&options, None)
        .unwrap()
        .expect("a path");
    assert!(std::path::Path::new(&key).exists(), "{key}");

    let base = serve(vec![respond("404 Not Found", "text/plain", b"gone")]);
    let cleared = card
        .download_image(&pool, Some(&format!("{base}/pic.png")), &storage, fetch())
        .await
        .unwrap();
    assert!(cleared.image_file_name.is_none());
    assert!(
        cleared.blurhash.is_none(),
        "a stale blurhash would render forever"
    );
    assert!(
        !std::path::Path::new(&key).exists(),
        "the object should be gone"
    );

    let base = serve(vec![respond("200 OK", "image/png", b"not really a png")]);
    let refused = cleared
        .download_image(&pool, Some(&format!("{base}/pic.png")), &storage, fetch())
        .await
        .unwrap();
    assert!(refused.image_file_name.is_none());

    let skipped = refused
        .download_image(&pool, Some("ftp://example.com/x.png"), &storage, fetch())
        .await
        .unwrap();
    assert_eq!(skipped.id, refused.id);

    let base = serve(vec![respond("200 OK", "image/png", &png)]);
    let restored = refused
        .download_image(&pool, Some(&format!("{base}/pic.png")), &storage, fetch())
        .await
        .unwrap();
    let key = restored
        .image_attachment()
        .path(&options, None)
        .unwrap()
        .expect("a path");
    assert!(std::path::Path::new(&key).exists());
    restored.destroy(&pool, &storage).await.unwrap();
    assert!(PreviewCard::find(&pool, restored.id).await.is_err());
    assert!(!std::path::Path::new(&key).exists());

    cleanup_images(&pool).await;
}
