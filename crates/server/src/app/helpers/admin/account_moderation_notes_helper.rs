use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::support::paperclip::attachment::Options;
use crate::vendor::action_view::{self, AttrValue, Content};

pub async fn admin_account_link_to(
    pool: &PgPool,
    account: Option<&AccountRow>,
    path: Option<&str>,
    paperclip: &Options,
) -> AppResult<Option<String>> {
    let Some(account) = account else {
        return Ok(None);
    };
    let suspended = suspended_account(pool, account).await?;
    let avatar = account.avatar_original_url(paperclip);
    Ok(Some(render_link(
        account,
        path.unwrap_or(&crate::config::Routes::admin_account_path(account.id)),
        "name-tag",
        suspended,
        Some(&avatar),
    )))
}

pub async fn admin_account_inline_link_to(
    pool: &PgPool,
    account: Option<&AccountRow>,
    path: Option<&str>,
) -> AppResult<Option<String>> {
    let Some(account) = account else {
        return Ok(None);
    };
    let suspended = suspended_account(pool, account).await?;
    Ok(Some(render_link(
        account,
        path.unwrap_or(&crate::config::Routes::admin_account_path(account.id)),
        "inline-name-tag",
        suspended,
        None,
    )))
}

async fn suspended_account(pool: &PgPool, account: &AccountRow) -> AppResult<bool> {
    if account.suspended_at.is_some() {
        return Ok(true);
    }
    if !account.is_local() {
        return Ok(false);
    }
    let user_present: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE account_id = $1)")
            .bind(account.id)
            .fetch_one(pool)
            .await?;
    Ok(!user_present)
}

fn render_link(
    account: &AccountRow,
    path: &str,
    base_class: &str,
    suspended: bool,
    avatar_url: Option<&str>,
) -> String {
    let account_name = match &account.domain {
        Some(domain) => format!("{}@{domain}", account.username),
        None => account.username.clone(),
    };
    let username = action_view::content_tag(
        "span",
        Some(&Content::text(&account_name)),
        &[("class".to_owned(), AttrValue::str("username"))],
    );
    let body = match avatar_url {
        Some(avatar_url) => action_view::safe_join(
            &[
                Content::safe(action_view::void(
                    "img",
                    &[
                        ("src".to_owned(), AttrValue::str(avatar_url)),
                        ("width".to_owned(), AttrValue::str("15")),
                        ("height".to_owned(), AttrValue::str("15")),
                        ("alt".to_owned(), AttrValue::str("")),
                        ("class".to_owned(), AttrValue::str("avatar")),
                    ],
                )),
                Content::safe(username),
            ],
            " ",
        ),
        None => username,
    };
    let class = if suspended {
        format!("{base_class} suspended")
    } else {
        base_class.to_owned()
    };
    action_view::link_to(
        Some(&Content::safe(body)),
        path,
        &[
            ("class".to_owned(), AttrValue::str(class)),
            ("title".to_owned(), AttrValue::str(&account_name)),
        ],
    )
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDateTime;

    use super::*;

    fn account() -> AccountRow {
        AccountRow {
            id: 123,
            username: "Alice".to_owned(),
            domain: None,
            display_name: String::new(),
            note: String::new(),
            uri: String::new(),
            url: None,
            actor_type: None,
            id_scheme: None,
            protocol: 0,
            locked: false,
            memorial: false,
            discoverable: None,
            indexable: false,
            hide_collections: None,
            trendable: None,
            moved_to_account_id: None,
            suspended_at: None,
            requested_deletion_at: None,
            suspension_origin: None,
            silenced_at: None,
            sensitized_at: None,
            last_webfingered_at: None,
            attribution_domains: None,
            also_known_as: None,
            inbox_url: String::new(),
            shared_inbox_url: String::new(),
            outbox_url: String::new(),
            followers_url: String::new(),
            following_url: String::new(),
            featured_collection_url: None,
            collections_url: None,
            public_key: String::new(),
            private_key: None,
            feature_approval_policy: 0,
            fields: None,
            created_at: NaiveDateTime::default(),
            updated_at: NaiveDateTime::default(),
            requested_review_at: None,
            reviewed_at: None,
            avatar_content_type: None,
            avatar_description: String::new(),
            avatar_file_name: None,
            avatar_file_size: None,
            avatar_remote_url: None,
            avatar_storage_schema_version: None,
            avatar_updated_at: None,
            header_content_type: None,
            header_description: String::new(),
            header_file_name: None,
            header_file_size: None,
            header_remote_url: String::new(),
            header_storage_schema_version: None,
            header_updated_at: None,
            show_featured: false,
            show_media: false,
            show_media_replies: false,
        }
    }

    #[test]
    fn moderation_links_match_the_upstream_helper_spec() {
        let account = account();
        assert_eq!(
            render_link(
                &account,
                "/admin/accounts/123",
                "inline-name-tag",
                false,
                None
            ),
            "<a class=\"inline-name-tag\" title=\"Alice\" href=\"/admin/accounts/123\"><span class=\"username\">Alice</span></a>"
        );
        let avatar = render_link(
            &account,
            "/admin/accounts/123",
            "name-tag",
            true,
            Some("/avatar.png"),
        );
        assert!(avatar.contains("class=\"name-tag suspended\""));
        assert!(avatar.contains("<img src=\"/avatar.png\" width=\"15\" height=\"15\""));
        assert!(avatar.contains("<span class=\"username\">Alice</span>"));
    }
}
