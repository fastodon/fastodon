use crate::app::controllers::application_controller::Web;
use crate::app::helpers::{accounts_helper, application_helper, routing_helper, wrapstodon_helper};
use crate::app::views::page::{self, Page, Request as PageRequest, UserChrome};
use crate::app::views::views_i18n::t_with;
use crate::error::AppResult;
use crate::models::{account::AccountRow, generated_annual_report::GeneratedAnnualReport};
use crate::AppState;

fn display_name(account: &AccountRow) -> String {
    accounts_helper::display_name(
        Some(&account.display_name),
        &account.username,
        false,
        |value| value.to_owned(),
    )
    .text
}

pub fn header_tags(
    title: &str,
    description: &str,
    site_title: &str,
    username: &str,
    image_url: Option<&str>,
    typescript_tag: &str,
) -> String {
    let tags = [
        crate::vendor::action_view::void(
            "meta",
            &[
                (
                    "content".to_owned(),
                    crate::vendor::action_view::AttrValue::str("noindex, noarchive"),
                ),
                (
                    "name".to_owned(),
                    crate::vendor::action_view::AttrValue::str("robots"),
                ),
            ],
        ),
        application_helper::opengraph("og:site_name", site_title),
        application_helper::opengraph("og:type", "article"),
        application_helper::opengraph("og:title", title),
        application_helper::opengraph("profile:username", username),
        crate::vendor::action_view::void(
            "meta",
            &[
                (
                    "content".to_owned(),
                    crate::vendor::action_view::AttrValue::str(description),
                ),
                (
                    "name".to_owned(),
                    crate::vendor::action_view::AttrValue::str("description"),
                ),
            ],
        ),
        application_helper::opengraph("og:description", description),
    ];
    let mut output = tags.join("\n");
    output.push_str("\n\n");
    if let Some(image_url) = image_url {
        output.push_str(
            &[
                application_helper::opengraph("og:image", image_url),
                application_helper::opengraph("og:image:type", "image/jpeg"),
                application_helper::opengraph("og:image:width", "1200"),
                application_helper::opengraph("og:image:height", "630"),
                application_helper::opengraph("twitter:card", "summary_large_image"),
            ]
            .join("\n"),
        );
        output.push_str("\n\n");
    } else {
        output.push('\n');
    }
    output.push_str(typescript_tag);
    output.push('\n');
    output
}

pub fn body(data: &str) -> String {
    format!("<div id=\"wrapstodon\"></div>\n{data}\n")
}

pub async fn render(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    account: &AccountRow,
    report: &GeneratedAnnualReport,
) -> AppResult<page::Rendered> {
    let name = display_name(account);
    let title = t_with(
        locale,
        "wrapstodon.title",
        &[("name", &name), ("year", &report.year.to_string())],
    );
    let description = t_with(locale, "wrapstodon.description", &[("name", &name)]);
    let archetype = report.data.get("archetype").and_then(|v| v.as_str());
    let image_url =
        if let Some(archetype @ ("lurker" | "booster" | "pollster" | "replier" | "oracle")) =
            archetype
        {
            let hosts = state.hosts();
            let assets = &state.runtime.renderer.ctx.assets;
            routing_helper::frontend_asset_url(
                &format!("images/archetypes/previews/{archetype}.jpg"),
                None,
                &state.vite.config,
                &state.vite.manifest,
                assets,
                &crate::config::Routes::from_hosts(&hosts),
            )
            .ok()
        } else {
            None
        };
    let header = header_tags(
        &title,
        &description,
        &page_site_title(state).await?,
        account.username.trim_start_matches('@'),
        image_url.as_deref(),
        &page::typescript_tag(state, "wrapstodon.tsx"),
    );
    let current_id = web.current.as_ref().map(|c| c.user.account_id);
    let data = wrapstodon_helper::render_wrapstodon_share_data(
        state,
        report.clone(),
        current_id,
        &state.hosts().local_domain,
    )
    .await?;
    let body = body(&data);
    let user = match web.current.as_ref() {
        Some(c) => Some(UserChrome::load(state.reading(), c.user.id).await?),
        None => None,
    };
    let token = web.csrf_token();
    let hosts = state.hosts();
    let chrome = page::chrome(
        state,
        &PageRequest {
            locale,
            user: user.as_ref(),
            csrf_token: Some(&token),
            skip_csrf_meta_tags: false,
            force_color_scheme: Some("dark"),
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
    )
    .await?;
    Ok(page::Rendered {
        body: page::render(
            &chrome,
            &Page {
                page_title: Some(&title),
                body_classes: None,
                header_tags: Some(&header),
                content: &body,
            },
        ),
        content_security_policy: chrome.content_security_policy,
    })
}

async fn page_site_title(state: &AppState) -> AppResult<String> {
    let mut redis = state.redis.clone();
    let settings = &state.runtime.settings;
    crate::app::presenters::instance_presenter::title(state.reading(), &mut redis, settings).await
}
