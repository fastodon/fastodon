use mastodon::support::paperclip::storage::http::{perform, Endpoint, Timeouts};
use mastodon::AppState;
use serde_json::Value;

async fn state() -> Option<AppState> {
    let db = crate::support::db::pg().await?;
    let redis = crate::support::db::redis("redis://127.0.0.1:6379/5").await?;
    Some(crate::support::app::state(
        db,
        redis.clone(),
        redis,
        [("RAILS_ENV".to_owned(), "test".to_owned())]
            .into_iter()
            .collect(),
        mastodon::config::RailsEnv::Test,
        "{}",
    ))
}

fn get(base: &str, path: &str) -> (u16, String, String, String) {
    let endpoint = Endpoint::parse(&format!("{base}{path}")).expect("a parseable endpoint");
    let response = perform("GET", &endpoint, &[], &[], Timeouts::default()).expect("a response");
    (
        response.status,
        response
            .header("content-type")
            .unwrap_or_default()
            .to_owned(),
        response
            .header("cache-control")
            .unwrap_or_default()
            .to_owned(),
        String::from_utf8_lossy(&response.body).into_owned(),
    )
}

#[tokio::test]
async fn the_nodeinfo_endpoints_serve_the_rails_documents() {
    let Some(state) = state().await else {
        eprintln!("skipping: PostgreSQL or Redis unavailable");
        return;
    };
    let mut redis = state.redis.clone();
    for key in [
        mastodon::app::controllers::well_known::node_info_controller::INDEX_CACHE_KEY,
        mastodon::app::controllers::well_known::node_info_controller::SHOW_CACHE_KEY,
    ] {
        mastodon::config::cache::delete(&mut redis, key)
            .await
            .unwrap();
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            mastodon::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await;
    });

    let (status, content_type, cache_control, body) = tokio::task::spawn_blocking({
        let base = base.clone();
        move || get(&base, "/.well-known/nodeinfo")
    })
    .await
    .unwrap();
    assert_eq!(status, 200);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(cache_control, "max-age=259200, public");
    let discovery: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        discovery["links"][0]["rel"],
        "http://nodeinfo.diaspora.software/ns/schema/2.0"
    );
    assert!(discovery["links"][0]["href"]
        .as_str()
        .unwrap()
        .ends_with("/nodeinfo/2.0"));

    let (status, content_type, cache_control, body) = tokio::task::spawn_blocking({
        let base = base.clone();
        move || get(&base, "/nodeinfo/2.0")
    })
    .await
    .unwrap();
    assert_eq!(status, 200);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(cache_control, "max-age=1800, public");
    let document: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(document["version"], "2.0");
    assert_eq!(document["software"]["name"], "mastodon");
    assert_eq!(document["protocols"], serde_json::json!(["activitypub"]));
    assert_eq!(
        document["services"],
        serde_json::json!({ "outbound": [], "inbound": [] })
    );
    assert!(document["usage"]["users"]["total"].is_i64());
    assert!(document["usage"]["users"]["activeMonth"].is_i64());
    assert!(document["usage"]["users"]["activeHalfyear"].is_i64());
    assert!(document["usage"]["localPosts"].is_i64());
    assert!(document["openRegistrations"].is_boolean());
    assert!(document["metadata"]["nodeName"].is_string());
    assert!(document["metadata"]["nodeDescription"].is_string());
    assert_eq!(document["metadata"]["optInServerDirectory"], false);
    assert_eq!(document["metadata"]["optInServerRecommendation"], false);

    let cached = mastodon::config::cache::read_raw(
        &mut redis,
        mastodon::app::controllers::well_known::node_info_controller::SHOW_CACHE_KEY,
    )
    .await
    .unwrap()
    .expect("the rendered body is cached raw, as render_with_cache does");
    assert_eq!(cached, body);

    let (_, _, _, second) = tokio::task::spawn_blocking({
        let base = base.clone();
        move || get(&base, "/nodeinfo/2.0")
    })
    .await
    .unwrap();
    assert_eq!(second, body);
}
