use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Extension;

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::views::page::{self, Request as PageRequest};
use crate::app::views::redirects::show::{self, Show};
use crate::error::AppResult;
use crate::AppState;

pub const VARY: &str = "Accept-Language";

pub async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards::default(),
    )
    .await
}

pub async fn finish(state: &AppState, web: &mut Web, redirect_path: Option<String>) -> Response {
    let Some(redirect_path) = redirect_path else {
        return web.halt(crate::error::AppError::NotFound);
    };

    match render(state, web, &redirect_path).await {
        Ok(rendered) => {
            let mut response = axum::response::Html(rendered.body).into_response();
            response
                .headers_mut()
                .insert(axum::http::header::VARY, HeaderValue::from_static(VARY));
            if let Ok(value) = HeaderValue::from_str(&rendered.content_security_policy) {
                response
                    .headers_mut()
                    .insert(crate::config::content_security_policy::HEADER, value);
            }
            web.finish(response)
        }
        Err(error) => web.halt(error),
    }
}

async fn render(state: &AppState, web: &mut Web, redirect_path: &str) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let user = crate::app::views::page::UserChrome::for_web(state, web).await?;
    let token = web.csrf_token();
    let hosts = state.hosts();

    let assets = &state.runtime.renderer.ctx.assets;
    let logo = crate::app::helpers::branding_helper::render_logo(
        &state.vite.config,
        &state.vite.manifest,
        assets,
    )
    .unwrap_or_default();

    let body = show::render(&Show {
        locale: &locale,
        domain: &hosts.local_domain,
        redirect_path,
        root_path: &web.routes.root_path(),
        logo: &logo,
    });
    let header_tags = show::header_tags(redirect_path);

    let chrome = page::chrome(
        state,
        &PageRequest::new(&locale, user.as_ref(), &token, &hosts.web_domain),
    )
    .await?;

    Ok(page::Rendered {
        body: page::render(
            &chrome,
            &page::Page {
                page_title: None,
                body_classes: Some(show::BODY_CLASSES),
                header_tags: Some(&header_tags),
                content: &body,
            },
        ),
        content_security_policy: chrome.content_security_policy,
    })
}
