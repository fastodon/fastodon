use std::io::{Read, Write};

use indexmap::IndexMap;
use mastodon::app::lib::request::{Environment, Transport};
use mastodon::app::lib::translation_service::{libre_translate::LibreTranslate, Service};
use mastodon::app::services::{fetch_oembed_service as oembed, translate_status_service};
use mastodon::config::cache;
use mastodon::error::AppError;
use mastodon::vendor::cidr::Cidr;
use redis::AsyncCommands;
use serde_json::json;

async fn redis() -> Option<redis::aio::ConnectionManager> {
    let url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_owned());
    let client = redis::Client::open(url).ok()?;
    match client.get_connection_manager().await {
        Ok(manager) => Some(manager),
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            None
        }
    }
}

#[tokio::test]
async fn an_oembed_endpoint_is_cached_where_it_is_read() {
    let Some(mut redis) = redis().await else {
        return;
    };
    let url = "https://oembed-cache.example/watch?v=1";
    let key = oembed::cache_key(url).unwrap();
    cache::delete(&mut redis, &key).await.unwrap();

    let endpoint =
        "https://oembed-cache.example/oembed?format=json&url=https://oembed-cache.example/watch";
    assert!(
        oembed::cache_endpoint(&mut redis, url, endpoint, oembed::Format::Json)
            .await
            .unwrap()
    );
    assert_eq!(
        cache::read(&mut redis, &key).await.unwrap(),
        Some(json!({
            "endpoint": "https://oembed-cache.example/oembed?format=json&url={url}",
            "format": "json",
        }))
    );
    assert!(
        !redis.exists::<_, bool>(&key).await.unwrap(),
        "nothing is written outside the cache namespace"
    );
    cache::delete(&mut redis, &key).await.unwrap();
}

#[tokio::test]
async fn the_translation_languages_are_cached_with_the_automatic_source() {
    let Some(mut redis) = redis().await else {
        return;
    };
    cache::delete(&mut redis, "translation_service/languages")
        .await
        .unwrap();
    // LibreTranslate, answering once.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0_u8; 4096];
        let _ = stream.read(&mut request);
        let body = r#"[{"code":"en","targets":["de","en"]},{"code":"de","targets":["en"]}]"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
    });
    let service = Service::LibreTranslate(LibreTranslate::new(&base, None));
    let environment = Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions: vec![Cidr::parse("127.0.0.0/8").unwrap()],
    };

    let expected: IndexMap<Option<String>, Vec<String>> = [
        (Some("en".to_owned()), vec!["de".to_owned()]),
        (Some("de".to_owned()), vec!["en".to_owned()]),
        (None, vec!["de".to_owned(), "en".to_owned()]),
    ]
    .into_iter()
    .collect();
    let fetched =
        translate_status_service::languages(&mut redis, &service, &environment, AppError::from)
            .await
            .unwrap();
    assert_eq!(fetched, expected);
    server.join().unwrap();
    // The server is gone: this is the cache.
    let cached =
        translate_status_service::languages(&mut redis, &service, &environment, AppError::from)
            .await
            .unwrap();
    assert_eq!(cached, expected);
    cache::delete(&mut redis, "translation_service/languages")
        .await
        .unwrap();
}
