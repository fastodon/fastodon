use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;

pub const POLICY: &str = "default-src 'none'; frame-ancestors 'none'; form-action 'none'";

pub const HEADER: &str = "content-security-policy";

/// Marks a response that a controller other than an API one rendered, though its route is mounted
/// with the API's: `/invite/:code` is `api/v1/invites#show` for JSON and `auth/registrations#new`
/// for a browser. Such a page keeps the policy its own controller gave it.
#[derive(Clone, Copy, Debug)]
pub struct NotApiController;

pub async fn layer(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if response.extensions().get::<NotApiController>().is_none() {
        response
            .headers_mut()
            .insert(HEADER, HeaderValue::from_static(POLICY));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_three_directives_without_a_fallback_survive() {
        assert_eq!(
            POLICY,
            "default-src 'none'; frame-ancestors 'none'; form-action 'none'"
        );
    }
}
