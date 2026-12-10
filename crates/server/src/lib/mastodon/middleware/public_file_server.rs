use axum::extract::{Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_ENCODING, CONTENT_SECURITY_POLICY, VARY, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use tower::ServiceExt;
use tower_http::services::ServeDir;

use crate::config::{env, Env, RailsEnv};

pub const CACHE_TTL: u64 = 28 * 24 * 60 * 60;
pub const SERVICE_WORKER_PATH: &str = "/sw.js";
pub const SERVICE_WORKER_TTL: u64 = 7 * 24 * 60 * 60;

#[derive(Clone)]
struct HeaderSettings {
    paperclip_root_url: String,
    public_root: std::path::PathBuf,
}

#[derive(Clone, Copy)]
struct DynamicResponse;

pub fn wrap(router: Router, environment: &Env, rails_env: RailsEnv) -> Router {
    if !rails_env.is_local() && !env::is_true(environment, "RAILS_SERVE_STATIC_FILES") {
        return router;
    }

    let public_root = crate::config::paths::rails_root(environment).join("public");
    let settings = HeaderSettings {
        paperclip_root_url: env::fetch(environment, "PAPERCLIP_ROOT_URL", "/system").to_owned(),
        public_root: public_root.clone(),
    };
    let fallback = router.layer(axum::middleware::from_fn(mark_dynamic_response));
    let plain = ServeDir::new(public_root)
        .fallback(fallback)
        .call_fallback_on_method_not_allowed(true);
    // `ActionDispatch::FileHandler` sends a file's `.br` or `.gz` copy, when there is one and the
    // client accepts it, for text, JavaScript and SVG; other files go out as they are.
    let precompressed = plain.clone().precompressed_br().precompressed_gzip();
    let files = tower::service_fn(move |request: Request| {
        let service = if compressible(request.uri().path()) {
            precompressed.clone()
        } else {
            plain.clone()
        };
        async move {
            service
                .oneshot(request)
                .await
                .map(|response| response.map(axum::body::Body::new))
        }
    });

    Router::new()
        .fallback_service(files)
        .layer(axum::middleware::from_fn_with_state(settings, set_headers))
}

async fn mark_dynamic_response(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.extensions_mut().insert(DynamicResponse);
    response
}

/// `FileHandler#compressible?`, for the type Rack gives the path's extension: `text/plain` when
/// it has none or Rack knows none.
fn compressible(path: &str) -> bool {
    let content_type = std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .and_then(|extension| mime_guess::from_ext(extension).first_raw())
        .unwrap_or("text/plain");
    ["text/", "application/javascript", "image/svg+xml"]
        .iter()
        .any(|prefix| content_type.starts_with(prefix))
}

/// Whether the file a request names has a `.br` or `.gz` copy, which is when `FileHandler` adds
/// `vary: accept-encoding`. `ServeDir` adds it to every file it could have sent compressed.
fn has_compressed_copy(public_root: &std::path::Path, request_path: &str) -> bool {
    let path = crate::vendor::rack::unescape_path(request_path);
    let relative = std::path::Path::new(path.trim_matches('/'));
    if relative
        .components()
        .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return false;
    }
    let mut file = public_root.join(relative);
    if file.is_dir() {
        file.push("index.html");
    }
    [".br", ".gz"].iter().any(|extension| {
        let mut copy = file.clone().into_os_string();
        copy.push(extension);
        std::path::Path::new(&copy).is_file()
    })
}

async fn set_headers(
    State(settings): State<HeaderSettings>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_owned();
    let mut response = next.run(request).await;
    if response.extensions().get::<DynamicResponse>().is_some() {
        return response;
    }
    // Rails leaves its content headers, `vary` among them, off a 304.
    if response.headers().contains_key(VARY)
        && (response.status() == StatusCode::NOT_MODIFIED
            || (!response.headers().contains_key(CONTENT_ENCODING)
                && !has_compressed_copy(&settings.public_root, &path)))
    {
        response.headers_mut().remove(VARY);
    }

    let cache_control = if path.starts_with(SERVICE_WORKER_PATH) {
        format!("public, max-age={SERVICE_WORKER_TTL}, must-revalidate")
    } else if path.starts_with(&settings.paperclip_root_url) {
        response.headers_mut().insert(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; form-action 'none'"),
        );
        format!("public, max-age={CACHE_TTL}, immutable")
    } else {
        format!("public, max-age={CACHE_TTL}, must-revalidate")
    };
    response.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_str(&cache_control).unwrap(),
    );
    response
        .headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

#[cfg(test)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::header::{
        CACHE_CONTROL, CONTENT_SECURITY_POLICY, IF_MODIFIED_SINCE, LAST_MODIFIED,
    };
    use axum::http::{Request, StatusCode};
    use axum::routing::get as route_get;
    use tower::ServiceExt;

    use super::*;

    fn environment(root: &std::path::Path, rails_env: &str) -> Env {
        [
            ("RAILS_ROOT".to_owned(), root.display().to_string()),
            ("RAILS_ENV".to_owned(), rails_env.to_owned()),
            ("PAPERCLIP_ROOT_URL".to_owned(), "/media".to_owned()),
        ]
        .into_iter()
        .collect()
    }

    async fn get(router: Router, path: &str) -> Response {
        router
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn serves_files_with_path_specific_headers_and_dynamic_fallback() {
        let root = tempfile::tempdir().unwrap();
        let public = root.path().join("public");
        std::fs::create_dir_all(public.join("sounds")).unwrap();
        std::fs::create_dir_all(public.join("media")).unwrap();
        std::fs::write(public.join("sw.js"), "worker").unwrap();
        std::fs::write(public.join("sounds/boop.ogg"), "sound").unwrap();
        std::fs::write(public.join("media/image.png"), "image").unwrap();
        let env = environment(root.path(), "test");
        let router = wrap(
            Router::new().route("/dynamic", route_get(|| async { "dynamic" })),
            &env,
            RailsEnv::from_env(&env),
        );

        let service_worker = get(router.clone(), "/sw.js").await;
        assert_eq!(service_worker.status(), StatusCode::OK);
        assert_eq!(
            service_worker.headers()[CACHE_CONTROL],
            "public, max-age=604800, must-revalidate"
        );
        assert_eq!(service_worker.headers()[X_CONTENT_TYPE_OPTIONS], "nosniff");

        let attachment = get(router.clone(), "/media/image.png").await;
        assert_eq!(attachment.status(), StatusCode::OK);
        assert_eq!(
            attachment.headers()[CACHE_CONTROL],
            "public, max-age=2419200, immutable"
        );
        assert_eq!(
            attachment.headers()[CONTENT_SECURITY_POLICY],
            "default-src 'none'; form-action 'none'"
        );
        assert_eq!(attachment.headers()[X_CONTENT_TYPE_OPTIONS], "nosniff");

        let ordinary = get(router.clone(), "/sounds/boop.ogg").await;
        assert_eq!(ordinary.status(), StatusCode::OK);
        assert_eq!(
            ordinary.headers()[CACHE_CONTROL],
            "public, max-age=2419200, must-revalidate"
        );
        let last_modified = ordinary.headers()[LAST_MODIFIED].clone();
        let conditional = router
            .clone()
            .oneshot(
                Request::get("/sounds/boop.ogg")
                    .header(IF_MODIFIED_SINCE, last_modified)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(conditional.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(conditional.headers()[X_CONTENT_TYPE_OPTIONS], "nosniff");

        let dynamic = get(router.clone(), "/dynamic").await;
        assert_eq!(dynamic.status(), StatusCode::OK);
        assert!(dynamic.headers().get(X_CONTENT_TYPE_OPTIONS).is_none());
        assert_eq!(
            to_bytes(dynamic.into_body(), usize::MAX).await.unwrap(),
            "dynamic"
        );
        let missing = get(router, "/missing").await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert!(missing.headers().get(X_CONTENT_TYPE_OPTIONS).is_none());
    }

    async fn get_accepting(router: Router, path: &str, accept_encoding: &str) -> Response {
        router
            .oneshot(
                Request::get(path)
                    .header(axum::http::header::ACCEPT_ENCODING, accept_encoding)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn sends_compressed_copies_of_text_scripts_and_svg_like_file_handler() {
        let root = tempfile::tempdir().unwrap();
        let packs = root.path().join("public/packs");
        std::fs::create_dir_all(&packs).unwrap();
        for (name, body) in [
            ("app.js", "script"),
            ("app.js.gz", "gzipped script"),
            ("app.js.br", "brotli script"),
            ("only-gzip.css", "style"),
            ("only-gzip.css.gz", "gzipped style"),
            ("plain.css", "plain style"),
            ("image.png", "image"),
            ("image.png.gz", "gzipped image"),
        ] {
            std::fs::write(packs.join(name), body).unwrap();
        }
        let env = environment(root.path(), "test");
        let router = wrap(Router::new(), &env, RailsEnv::from_env(&env));
        let body = |response: Response| async move {
            String::from_utf8(
                to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap()
        };

        let brotli = get_accepting(router.clone(), "/packs/app.js", "gzip, br").await;
        assert_eq!(brotli.headers()[CONTENT_ENCODING], "br");
        assert_eq!(brotli.headers()[VARY], "accept-encoding");
        assert!(brotli.headers()[axum::http::header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .contains("javascript"));
        assert_eq!(body(brotli).await, "brotli script");

        let gzip = get_accepting(router.clone(), "/packs/only-gzip.css", "gzip, br").await;
        assert_eq!(gzip.headers()[CONTENT_ENCODING], "gzip");
        assert_eq!(body(gzip).await, "gzipped style");

        // A copy the client does not accept still varies the response.
        let identity = get(router.clone(), "/packs/app.js").await;
        assert!(identity.headers().get(CONTENT_ENCODING).is_none());
        assert_eq!(identity.headers()[VARY], "accept-encoding");
        assert_eq!(body(identity).await, "script");

        let without_copy = get_accepting(router.clone(), "/packs/plain.css", "gzip").await;
        assert!(without_copy.headers().get(CONTENT_ENCODING).is_none());
        assert!(without_copy.headers().get(VARY).is_none());
        assert_eq!(body(without_copy).await, "plain style");

        let image = get_accepting(router.clone(), "/packs/image.png", "gzip").await;
        assert!(image.headers().get(CONTENT_ENCODING).is_none());
        assert!(image.headers().get(VARY).is_none());
        assert_eq!(body(image).await, "image");

        let last_modified =
            get(router.clone(), "/packs/app.js").await.headers()[LAST_MODIFIED].clone();
        let conditional = router
            .oneshot(
                Request::get("/packs/app.js")
                    .header(axum::http::header::ACCEPT_ENCODING, "gzip")
                    .header(IF_MODIFIED_SINCE, last_modified)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(conditional.status(), StatusCode::NOT_MODIFIED);
        assert!(conditional.headers().get(VARY).is_none());
    }

    #[tokio::test]
    async fn production_requires_the_static_files_flag() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("public")).unwrap();
        std::fs::write(root.path().join("public/robots.txt"), "robots").unwrap();
        let env = environment(root.path(), "production");
        let router = wrap(Router::new(), &env, RailsEnv::from_env(&env));
        assert_eq!(
            get(router, "/robots.txt").await.status(),
            StatusCode::NOT_FOUND
        );

        let mut enabled = env;
        enabled.insert("RAILS_SERVE_STATIC_FILES".to_owned(), "true".to_owned());
        let router = wrap(Router::new(), &enabled, RailsEnv::from_env(&enabled));
        assert_eq!(get(router, "/robots.txt").await.status(), StatusCode::OK);
    }
}
