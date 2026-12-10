use crate::vendor::ruby_string::is_blank;
use std::path::PathBuf;

pub async fn generate_static_pages(env: &crate::config::Env) -> std::io::Result<PathBuf> {
    let destination = crate::config::paths::rails_root(env).join("public/assets/500.html");
    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let html = crate::app::views::errors::render_from_env(env, "en", 500).await;
    tokio::fs::write(&destination, html).await?;
    Ok(destination)
}

pub fn encryption_secrets(env: &crate::config::Env) -> Option<String> {
    let keys = [
        "ACTIVE_RECORD_ENCRYPTION_DETERMINISTIC_KEY",
        "ACTIVE_RECORD_ENCRYPTION_KEY_DERIVATION_SALT",
        "ACTIVE_RECORD_ENCRYPTION_PRIMARY_KEY",
    ];
    let already_set = keys
        .iter()
        .any(|key| crate::config::env::get(env, key).is_some_and(|value| !is_blank(value)));
    if already_set && !crate::config::env::is_true(env, "IGNORE_ALREADY_SET_SECRETS") {
        return None;
    }
    let mut out = String::new();
    if already_set {
        out.push_str("WARNING: It looks like encryption secrets have already been set.\nWARNING: Ensure you are not changing secrets for a Mastodon installation that already uses them, as this will cause data loss and other issues that are difficult to recover from.\nWARNING: Only proceed if you are absolutely sure of what you are doing!\n");
    }
    out.push_str("Add the following secret environment variables to your Mastodon environment (e.g. .env.production), ensure they are shared across all your nodes and do not change them after they are set: \n\n# Do NOT change these variables once they are set\n");
    for key in keys {
        out.push_str(key);
        out.push('=');
        out.push_str(&crate::vendor::secure_random::alphanumeric(32));
        out.push('\n');
    }
    Some(out)
}

pub const ALREADY_SET_SECRETS: &str = "Secrets for this server have already been set, this step can likely be ignored!\nIn the unlikely event you need to generate new secrets, re-run this command with `IGNORE_ALREADY_SET_SECRETS=true`.\n";

struct SampleStatus<'a> {
    id: i64,
    account_id: i64,
    text: &'a str,
    spoiler: &'a str,
    language: Option<&'a str>,
    visibility: i32,
    reply_to: Option<i64>,
    reblog_of: Option<i64>,
    sensitive: bool,
    uri: Option<&'a str>,
    url: Option<&'a str>,
    quote_policy: i32,
}

pub async fn populate_sample_data(
    pool: &sqlx::PgPool,
    redis: &mut redis::aio::ConnectionManager,
    env: &crate::config::Env,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    binaries: &crate::models::media_attachment::Binaries,
) -> crate::error::AppResult<()> {
    if crate::config::RailsEnv::from_env(env).is_production() {
        return Err(crate::error::AppError::Validation(
            "Sample data cannot be populated in production".to_owned(),
        ));
    }
    for (id, username) in [
        (10_000_000_i64, "showcase_account"),
        (10_000_002, "showcase_sidekick"),
    ] {
        let mut transaction = pool.begin().await?;
        let inserted = sqlx::query("INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now()) ON CONFLICT (id) DO NOTHING")
            .bind(id).bind(username).execute(&mut *transaction).await?;
        if inserted.rows_affected() > 0 {
            let (private_key, public_key) = crate::models::account::generate_keys_detached()
                .await
                .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
            crate::models::keypair::insert_local(
                &mut transaction,
                id,
                &crate::models::keypair::generated_local_fragment(),
                &public_key,
                &private_key,
            )
            .await?;
        }
        transaction.commit().await?;
    }
    sqlx::query("INSERT INTO accounts (id,username,domain,uri,url,locked,created_at,updated_at) VALUES (10000001,'fake.example','example.org','https://example.org/foo/bar','https://example.org/foo/bar',true,now(),now()) ON CONFLICT (id) DO NOTHING")
        .execute(pool)
        .await?;
    sqlx::query("UPDATE accounts SET display_name='Mastodon test/showcase account',note='Test account to showcase many Mastodon features. Most of its posts are public, but some are private!',updated_at=now() WHERE id=10000000")
        .execute(pool)
        .await?;
    for account_id in [10_000_000_i64, 10_000_001, 10_000_002] {
        sqlx::query("INSERT INTO account_stats (account_id,created_at,updated_at) VALUES ($1,now(),now()) ON CONFLICT (account_id) DO NOTHING")
            .bind(account_id)
            .execute(pool)
            .await?;
    }
    let password = crate::app::lib::request::detached(|| {
        bcrypt::hash(crate::vendor::secure_random::hex(32), bcrypt::DEFAULT_COST)
    })
    .await
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    let showcase_email = crate::config::env::get(env, "TEST_DATA_SHOWCASE_EMAIL")
        .unwrap_or("showcase_account@joinmastodon.org");
    let sidekick_email = crate::config::env::get(env, "TEST_DATA_SHOWCASE_SIDEKICK_EMAIL")
        .unwrap_or("showcase_sidekick@joinmastodon.org");
    for (id, account_id, email) in [
        (10_000_000_i64, 10_000_000_i64, showcase_email),
        (10_000_001_i64, 10_000_002_i64, sidekick_email),
    ] {
        sqlx::query("INSERT INTO users (id,account_id,email,encrypted_password,confirmed_at,approved,created_at,updated_at) VALUES ($1,$2,$3,$4,now(),true,now(),now()) ON CONFLICT (id) DO NOTHING")
            .bind(id)
            .bind(account_id)
            .bind(email)
            .bind(&password)
            .execute(pool)
            .await?;
        sqlx::query("UPDATE users SET confirmed_at=COALESCE(confirmed_at,now()),approved=true,updated_at=now() WHERE id=$1")
            .bind(id)
            .execute(pool)
            .await?;
    }
    let remote_html = r#"<p>This is a post with a variety of HTML in it</p>
<p>For instance, <strong>this text is bold</strong> and <b>this one as well</b>, while <del>this text is stricken through</del> and <s>this one as well</s>.</p>
<blockquote>
  <p>This thing, here, is a block quote<br/>with some <strong>bold</strong> as well</p>
  <ul>
    <li>a list item</li>
    <li>
      and another with
      <ul>
        <li>nested</li>
        <li>items!</li>
      </ul>
    </li>
  </ul>
</blockquote>
<pre><code></code></pre>
<p>And this is <code>inline</code> code</p>
<p>Finally, please observe this Ruby element: <ruby> 明日 <rp>(</rp><rt>Ashita</rt><rp>)</rp> </ruby></p>
"#;
    let statuses = [
        SampleStatus {
            id: 10_000_000,
            account_id: 10_000_000,
            text: "Ceci est un sondage public écrit en Français",
            spoiler: "",
            language: Some("fr"),
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_001,
            account_id: 10_000_000,
            text: "This is a private message written in English",
            spoiler: "",
            language: Some("en"),
            visibility: 2,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_002,
            account_id: 10_000_000,
            text: "This is a public self-reply written in English; it has a CW and a multi-choice poll",
            spoiler: "poll (CW example)",
            language: Some("en"),
            visibility: 0,
            reply_to: Some(10_000_000),
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_003,
            account_id: 10_000_000,
            text: "This is an unlisted (Quiet Public) self-reply written in #English; it has a CW, mentions @showcase_account, and uses an emoji 🦣",
            spoiler: "CW example",
            language: Some("en"),
            visibility: 1,
            reply_to: Some(10_000_002),
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_004,
            account_id: 10_000_000,
            text: "This is a public status with a picture and tags. The attached picture has an alt text\n\n#Mastodon #Logo #English #Test",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_005,
            account_id: 10_000_000,
            text: "This is the same public status with a picture and tags, but it is marked as sensitive. The attached picture has an alt text\n\n#Mastodon #Logo #English #Test",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: Some(10_000_004),
            reblog_of: None,
            sensitive: true,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_006,
            account_id: 10_000_000,
            text: "This is the same public status with a picture and tags, but it is behind a CW. The attached picture has an alt text\n\n#Mastodon #Logo #English #Test",
            spoiler: "Mastodon logo",
            language: None,
            visibility: 0,
            reply_to: Some(10_000_005),
            reblog_of: None,
            sensitive: true,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_007,
            account_id: 10_000_000,
            text: "This is the same public status with an audio file and tags. The attached picture has an alt text\n\n#Mastodon #English #Test",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: Some(10_000_006),
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_008,
            account_id: 10_000_000,
            text: "This is the same public status with an audio file and tags, but it is marked as sensitive. The attached picture has an alt text\n\n#Mastodon #English #Test",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: Some(10_000_007),
            reblog_of: None,
            sensitive: true,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_009,
            account_id: 10_000_000,
            text: "This is the same public status with an audio file and tags, but it is behind a CW. The attached picture has an alt text\n\n#Mastodon #English #Test",
            spoiler: "Mastodon boop",
            language: None,
            visibility: 0,
            reply_to: Some(10_000_008),
            reblog_of: None,
            sensitive: true,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_010,
            account_id: 10_000_000,
            text: "This is a post with multiple attachments, not all of which have a description\n\n#Mastodon #English #Test",
            spoiler: "multiple attachments",
            language: None,
            visibility: 0,
            reply_to: Some(10_000_009),
            reblog_of: None,
            sensitive: true,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_011,
            account_id: 10_000_001,
            text: remote_html,
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: Some("https://example.org/foo/bar/baz"),
            url: Some("https://example.org/foo/bar/baz"),
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_012,
            account_id: 10_000_000,
            text: "",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: Some(10_000_011),
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_013,
            account_id: 10_000_000,
            text: "This is a quote of a post that does not exist",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_014,
            account_id: 10_000_000,
            text: "This is a quote of a public self-post",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_015,
            account_id: 10_000_000,
            text: "This is a quote of a public self-post which itself is a self-quote",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_016,
            account_id: 10_000_000,
            text: "This is a recursive self-quote; no real reason for it to exist, but just to make sure we handle them gracefuly",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_017,
            account_id: 10_000_000,
            text: "This is a public post of a private self-post: the quoted post should not be visible to non-followers",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_018,
            account_id: 10_000_000,
            text: "This is a quote without CW of a quoted post that has a CW",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_019,
            account_id: 10_000_000,
            text: "This is a quote with a CW of a quoted post that itself has a CW",
            spoiler: "Quote post with a CW",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_020,
            account_id: 10_000_000,
            text: "This quote post is pending",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_021,
            account_id: 10_000_000,
            text: "This quote post is rejected",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_022,
            account_id: 10_000_000,
            text: "This quote post is revoked",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_023,
            account_id: 10_000_001,
            text: "<p>This is a self-quote of a remote formatted post</p>\n<p class=\"quote-inline\">RE: <a href=\"https://example.org/foo/bar/baz\">https://example.org/foo/bar/baz</a></p>\n",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: Some("https://example.org/foo/bar/quote"),
            url: Some("https://example.org/foo/bar/quote"),
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_024,
            account_id: 10_000_000,
            text: "",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: Some(10_000_023),
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_025,
            account_id: 10_000_000,
            text: "This is a status with a picture and tags which also quotes a status with a picture.\n\n#Mastodon #Test",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_026,
            account_id: 10_000_002,
            text: "This post only exists to be quoted.",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_027,
            account_id: 10_000_000,
            text: "This is a quote of a different user.",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_028,
            account_id: 10_000_000,
            text: "This should have a preview card: https://joinmastodon.org",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_029,
            account_id: 10_000_000,
            text: "This should quote a post with a preview card",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 0,
        },
        SampleStatus {
            id: 10_000_030,
            account_id: 10_000_001,
            text: "This post has a manual quote policy",
            spoiler: "",
            language: None,
            visibility: 0,
            reply_to: None,
            reblog_of: None,
            sensitive: false,
            uri: None,
            url: None,
            quote_policy: 2,
        },
    ];
    for status in statuses {
        sqlx::query("INSERT INTO statuses (id,account_id,text,spoiler_text,language,visibility,in_reply_to_id,in_reply_to_account_id,reblog_of_id,sensitive,uri,url,quote_approval_policy,local,reply,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,CASE WHEN $7::bigint IS NULL THEN NULL ELSE $2 END,$8,$9,$10,$11,$12,CASE WHEN $10::text IS NULL THEN true ELSE false END,$7::bigint IS NOT NULL,now(),now()) ON CONFLICT (id) DO NOTHING")
            .bind(status.id).bind(status.account_id).bind(status.text).bind(status.spoiler)
            .bind(status.language).bind(status.visibility).bind(status.reply_to).bind(status.reblog_of)
            .bind(status.sensitive).bind(status.uri).bind(status.url).bind(status.quote_policy)
            .execute(pool).await?;
        sqlx::query("INSERT INTO status_stats (status_id,created_at,updated_at) VALUES ($1,now(),now()) ON CONFLICT (status_id) DO NOTHING")
            .bind(status.id).execute(pool).await?;
    }
    let media = [
        (
            10_000_000_i64,
            "600x400.png",
            Some("Mastodon logo"),
            10_000_004_i64,
        ),
        (10_000_001, "600x400.png", Some("Mastodon logo"), 10_000_005),
        (10_000_002, "600x400.png", Some("Mastodon logo"), 10_000_006),
        (10_000_003, "boop.ogg", Some("Mastodon boop"), 10_000_007),
        (10_000_004, "boop.ogg", Some("Mastodon boop"), 10_000_008),
        (10_000_005, "boop.ogg", Some("Mastodon boop"), 10_000_009),
        (10_000_006, "600x400.png", Some("Mastodon logo"), 10_000_010),
        (10_000_007, "attachment.jpg", None, 10_000_010),
        (
            10_000_008,
            "avatar-high.gif",
            Some("Walking cartoon cat"),
            10_000_010,
        ),
        (
            10_000_009,
            "text.png",
            Some("Text saying “Hello Mastodon”"),
            10_000_010,
        ),
        (10_000_010, "attachment.jpg", None, 10_000_025),
    ];
    for (id, filename, description, status_id) in media {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM media_attachments WHERE id=$1)")
                .bind(id)
                .fetch_one(pool)
                .await?;
        if !exists {
            // Upstream opens `spec/fixtures/files/<name>` in its source checkout; this checkout
            // keeps upstream's copy of those files with the server's test fixtures.
            let path = crate::config::paths::rails_root(env)
                .join("crates/server/tests/fixtures/files")
                .join(filename);
            let bytes = tokio::fs::read(&path)
                .await
                .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
            crate::models::media_attachment::MediaAttachmentRow::create_local(
                pool,
                storage,
                binaries,
                &crate::models::media_attachment::NewLocalMediaAttachment {
                    id: Some(id),
                    account_id: 10_000_000,
                    file: Some((&bytes, filename)),
                    description: description.map(str::to_owned),
                    ..crate::models::media_attachment::NewLocalMediaAttachment::default()
                },
            )
            .await?;
        }
        sqlx::query("UPDATE media_attachments SET status_id=$2,updated_at=now() WHERE id=$1")
            .bind(id)
            .bind(status_id)
            .execute(pool)
            .await?;
    }
    for (status_id, ordered) in [
        (10_000_004_i64, vec![10_000_000_i64]),
        (10_000_005, vec![10_000_001]),
        (10_000_006, vec![10_000_002]),
        (10_000_007, vec![10_000_003]),
        (10_000_008, vec![10_000_004]),
        (10_000_009, vec![10_000_005]),
        (
            10_000_010,
            vec![10_000_006, 10_000_007, 10_000_008, 10_000_009],
        ),
        (10_000_025, vec![10_000_010]),
    ] {
        sqlx::query(
            "UPDATE statuses SET ordered_media_attachment_ids=$2,updated_at=now() WHERE id=$1",
        )
        .bind(status_id)
        .bind(ordered)
        .execute(pool)
        .await?;
    }
    for (status_id, options, multiple) in [
        (
            10_000_000_i64,
            vec!["ceci est un choix", "ceci est un autre choix"],
            false,
        ),
        (
            10_000_002_i64,
            vec![
                "this is a choice",
                "this is another choice",
                "you can chose any number of them",
            ],
            true,
        ),
    ] {
        let poll_id: i64 = sqlx::query_scalar("INSERT INTO polls (account_id,status_id,options,cached_tallies,expires_at,multiple,voters_count,created_at,updated_at) SELECT 10000000,$1,$2,array_fill(0::bigint,ARRAY[array_length($2::varchar[],1)]),now()+interval '1 day',$3,0,now(),now() WHERE NOT EXISTS (SELECT 1 FROM polls WHERE status_id=$1) RETURNING id")
            .bind(status_id).bind(options).bind(multiple).fetch_optional(pool).await?
            .unwrap_or(sqlx::query_scalar("SELECT id FROM polls WHERE status_id=$1").bind(status_id).fetch_one(pool).await?);
        sqlx::query("UPDATE statuses SET poll_id=$2 WHERE id=$1")
            .bind(status_id)
            .bind(poll_id)
            .execute(pool)
            .await?;
    }
    sqlx::query("INSERT INTO mentions (status_id,account_id,created_at,updated_at) SELECT 10000003,10000000,now(),now() WHERE NOT EXISTS (SELECT 1 FROM mentions WHERE status_id=10000003 AND account_id=10000000)").execute(pool).await?;
    let quotes = [
        (10_000_000_i64, 10_000_013_i64, None, None, 0),
        (10_000_001, 10_000_014, Some(10_000_004), None, 1),
        (10_000_002, 10_000_015, Some(10_000_014), None, 1),
        (10_000_003, 10_000_016, Some(10_000_016), None, 1),
        (10_000_004, 10_000_017, Some(10_000_001), None, 1),
        (10_000_005, 10_000_018, Some(10_000_002), None, 1),
        (10_000_006, 10_000_019, Some(10_000_002), None, 1),
        (
            10_000_007,
            10_000_020,
            Some(10_000_011),
            Some("https://foo/bar"),
            0,
        ),
        (
            10_000_008,
            10_000_021,
            Some(10_000_011),
            Some("https://foo/foo"),
            2,
        ),
        (
            10_000_009,
            10_000_022,
            Some(10_000_011),
            Some("https://foo/baz"),
            3,
        ),
        (10_000_010, 10_000_023, Some(10_000_011), None, 1),
        (10_000_011, 10_000_025, Some(10_000_004), None, 1),
        (
            10_000_012,
            10_000_027,
            Some(10_000_026),
            Some("https://foo/cross-account-quote"),
            1,
        ),
        (10_000_013, 10_000_029, Some(10_000_028), None, 1),
    ];
    for (id, status_id, quoted_status_id, activity_uri, state) in quotes {
        let quoted_account_id: Option<i64> = match quoted_status_id {
            Some(id) => {
                sqlx::query_scalar("SELECT account_id FROM statuses WHERE id=$1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?
            }
            None => None,
        };
        sqlx::query("INSERT INTO quotes (id,account_id,status_id,quoted_status_id,quoted_account_id,activity_uri,state,created_at,updated_at) VALUES ($1,(SELECT account_id FROM statuses WHERE id=$2),$2,$3,$4,$5,$6,now(),now()) ON CONFLICT (id) DO NOTHING")
            .bind(id).bind(status_id).bind(quoted_status_id).bind(quoted_account_id).bind(activity_uri).bind(state).execute(pool).await?;
    }
    for (id, status_id) in [(10_000_000_i64, 10_000_002_i64), (10_000_001, 10_000_001)] {
        sqlx::query("INSERT INTO status_pins (id,account_id,status_id,created_at,updated_at) VALUES ($1,10000000,$2,now(),now()) ON CONFLICT (id) DO NOTHING").bind(id).bind(status_id).execute(pool).await?;
    }
    for (id, name) in [
        (10_000_031_i64, "Showcase Collection"),
        (10_000_032, "Another Collection"),
    ] {
        sqlx::query("INSERT INTO collections (id,account_id,name,description,local,sensitive,discoverable,created_at,updated_at) VALUES ($1,10000000,$2,'super cool description',true,false,true,now(),now()) ON CONFLICT (id) DO NOTHING").bind(id).bind(name).execute(pool).await?;
    }
    let report_id: i64 = sqlx::query_scalar("INSERT INTO reports (account_id,target_account_id,comment,created_at,updated_at) SELECT 10000002,10000000,'not very nice',now(),now() WHERE NOT EXISTS (SELECT 1 FROM reports WHERE account_id=10000002 AND target_account_id=10000000 AND comment='not very nice') RETURNING id")
        .fetch_optional(pool).await?.unwrap_or(sqlx::query_scalar("SELECT id FROM reports WHERE account_id=10000002 AND target_account_id=10000000 AND comment='not very nice' ORDER BY id LIMIT 1").fetch_one(pool).await?);
    for collection_id in [10_000_031_i64, 10_000_032] {
        sqlx::query("INSERT INTO collection_reports (collection_id,report_id,created_at,updated_at) SELECT $1,$2,now(),now() WHERE NOT EXISTS (SELECT 1 FROM collection_reports WHERE collection_id=$1 AND report_id=$2)").bind(collection_id).bind(report_id).execute(pool).await?;
    }
    sqlx::query("INSERT INTO reports (account_id,target_account_id,comment,status_ids,created_at,updated_at) SELECT 10000002,10000000,'very unique comment',ARRAY[10000028,10000027]::bigint[],now(),now() WHERE NOT EXISTS (SELECT 1 FROM reports WHERE account_id=10000002 AND target_account_id=10000000 AND comment='very unique comment')").execute(pool).await?;
    for status_id in [
        10_000_002_i64,
        10_000_003,
        10_000_004,
        10_000_005,
        10_000_006,
        10_000_007,
        10_000_008,
        10_000_009,
        10_000_010,
        10_000_025,
    ] {
        let status = crate::models::status::StatusRow::find(pool, status_id).await?;
        crate::app::services::process_hashtags_service::call(pool, redis, &status, &[]).await?;
    }
    crate::app::workers::perform_async(
        redis,
        crate::app::workers::link_crawl(),
        vec![serde_json::json!(10_000_028_i64)],
    )
    .await?;
    Ok(())
}
