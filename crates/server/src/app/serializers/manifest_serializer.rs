use crate::vendor::ruby_string::is_present;
use serde_json::{Map, Value};

use crate::app::lib::inline_renderer::Renderer;
use crate::models::site_upload::{SiteUpload, ANDROID_ICON_SIZES};

pub fn serialize(
    title: &str,
    app_icon: Option<&SiteUpload>,
    renderer: &Renderer,
    vite: &crate::vendor::vite_ruby::Config,
    manifest: &crate::vendor::vite_ruby::Manifest,
) -> Result<Value, crate::app::helpers::routing_helper::Error> {
    let mut output = Map::new();
    output.insert("id".to_owned(), Value::String("/home".to_owned()));
    output.insert("name".to_owned(), Value::String(title.to_owned()));
    output.insert("short_name".to_owned(), Value::String(title.to_owned()));
    output.insert(
        "icons".to_owned(),
        Value::Array(
            ANDROID_ICON_SIZES
                .into_iter()
                .map(|size| {
                    let custom = app_icon
                        .map(|icon| icon.file_url(&renderer.paperclip, Some(&size.to_string())))
                        .filter(|url| is_present(url));
                    let source = match custom {
                        Some(url) => {
                            crate::vendor::ruby_uri::join(&renderer.ctx.routes.root_url(), &url)
                                .map_err(crate::app::helpers::routing_helper::Error::Uri)?
                        }
                        None => crate::app::helpers::routing_helper::frontend_asset_url(
                            &format!("icons/android-chrome-{size}x{size}.png"),
                            None,
                            vite,
                            manifest,
                            &renderer.ctx.assets,
                            &renderer.ctx.routes,
                        )?,
                    };
                    Ok(serde_json::json!({
                        "src": source,
                        "sizes": format!("{size}x{size}"),
                        "type": "image/png",
                        "purpose": "any maskable"
                    }))
                })
                .collect::<Result<Vec<_>, crate::app::helpers::routing_helper::Error>>()?,
        ),
    );
    output.insert("display".to_owned(), Value::String("standalone".to_owned()));
    output.insert("start_url".to_owned(), Value::String("/".to_owned()));
    output.insert("scope".to_owned(), Value::String("/".to_owned()));
    output.insert(
        "share_target".to_owned(),
        serde_json::json!({
            "url_template": "share?title={title}&text={text}&url={url}",
            "action": "share",
            "method": "GET",
            "enctype": "application/x-www-form-urlencoded",
            "params": {
                "title": "title",
                "text": "text",
                "url": "url"
            }
        }),
    );
    output.insert(
        "shortcuts".to_owned(),
        serde_json::json!([
            { "name": "Compose new post", "url": "/publish" },
            { "name": "Notifications", "url": "/notifications" },
            { "name": "Explore", "url": "/explore" }
        ]),
    );
    output.insert("prefer_related_applications".to_owned(), Value::Bool(true));
    output.insert(
        "related_applications".to_owned(),
        serde_json::json!([
            {
                "platform": "play",
                "url": "https://play.google.com/store/apps/details?id=org.joinmastodon.android",
                "id": "org.joinmastodon.android"
            },
            {
                "platform": "itunes",
                "url": "https://apps.apple.com/us/app/mastodon-for-iphone/id1571998974",
                "id": "id1571998974"
            },
            {
                "platform": "f-droid",
                "url": "https://f-droid.org/en/packages/org.joinmastodon.android/",
                "id": "org.joinmastodon.android"
            }
        ]),
    );
    Ok(Value::Object(output))
}
