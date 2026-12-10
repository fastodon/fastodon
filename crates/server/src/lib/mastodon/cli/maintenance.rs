use redis::aio::ConnectionManager;
use sqlx::{Acquire, PgConnection, PgPool, Postgres, Transaction};

pub const MIN_SUPPORTED_VERSION: i64 = 20191001213028;
pub const MAX_SUPPORTED_VERSION: i64 = 20231023105620;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "Your version of the database schema is too old and is not supported by this script.\nPlease update to at least Mastodon 3.0.0 before running this script.\n"
    )]
    SchemaTooOld,
    #[error("Stopping maintenance script because data is more recent than script version.")]
    SchemaTooNew,
    #[error(
        "It seems Sidekiq is running. All Mastodon processes need to be stopped when using this script."
    )]
    SidekiqRunning,
    #[error("Maintenance process stopped.")]
    Cancelled,
    #[error("Invalid account selection")]
    InvalidSelection,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    Cache(#[from] crate::support::mastodon::cli::cache::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readiness {
    pub schema_version: i64,
    pub newer_than_supported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAccountChoice {
    pub id: i64,
    pub username: String,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
    pub last_sign_in_at: Option<chrono::NaiveDateTime>,
    pub statuses_count: i64,
    pub last_status_at: Option<chrono::NaiveDateTime>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub messages: Vec<String>,
}

pub async fn readiness(pool: &PgPool, redis: &mut ConnectionManager) -> Result<Readiness, Error> {
    let version: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(version::bigint),0) FROM schema_migrations")
            .fetch_one(pool)
            .await?;
    if version < MIN_SUPPORTED_VERSION {
        return Err(Error::SchemaTooOld);
    }
    let process_ids: Vec<String> = redis::cmd("SMEMBERS")
        .arg("processes")
        .query_async(redis)
        .await?;
    for process_id in process_ids {
        let exists: bool = redis::cmd("HEXISTS")
            .arg(&process_id)
            .arg("info")
            .query_async(redis)
            .await?;
        if exists {
            return Err(Error::SidekiqRunning);
        }
        redis::cmd("SREM")
            .arg("processes")
            .arg(process_id)
            .query_async::<()>(redis)
            .await?;
    }
    Ok(Readiness {
        schema_version: version,
        newer_than_supported: version > MAX_SUPPORTED_VERSION,
    })
}

async fn table_exists(pool: &PgPool, table: &str) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query_scalar::<_, Option<String>>("SELECT to_regclass($1)::text")
            .bind(format!("public.{table}"))
            .fetch_one(pool)
            .await?
            .is_some(),
    )
}

async fn drop_indexes(pool: &PgPool, names: &[&str]) -> Result<Vec<String>, sqlx::Error> {
    let mut definitions = Vec::new();
    for name in names {
        if let Some(definition) = sqlx::query_scalar::<_, String>(
            "SELECT indexdef FROM pg_indexes WHERE schemaname='public' AND indexname=$1",
        )
        .bind(name)
        .fetch_optional(pool)
        .await?
        {
            definitions.push(definition);
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP INDEX IF EXISTS \"{name}\""
            )))
            .execute(pool)
            .await?;
        } else if let Some(definition) = current_index_definition(name) {
            definitions.push(definition.to_owned());
        }
    }
    Ok(definitions)
}

fn current_index_definition(name: &str) -> Option<&'static str> {
    match name {
        "index_users_on_confirmation_token" => Some(
            "CREATE UNIQUE INDEX index_users_on_confirmation_token ON public.users USING btree (confirmation_token)",
        ),
        "index_users_on_email" => {
            Some("CREATE UNIQUE INDEX index_users_on_email ON public.users USING btree (email)")
        }
        "index_users_on_reset_password_token" => Some(
            "CREATE UNIQUE INDEX index_users_on_reset_password_token ON public.users USING btree (reset_password_token text_pattern_ops) WHERE reset_password_token IS NOT NULL",
        ),
        "index_account_domain_blocks_on_account_id_and_domain" => Some(
            "CREATE UNIQUE INDEX index_account_domain_blocks_on_account_id_and_domain ON public.account_domain_blocks USING btree (account_id, domain)",
        ),
        "index_announcement_reactions_on_account_id_and_announcement_id" => Some(
            "CREATE UNIQUE INDEX index_announcement_reactions_on_account_id_and_announcement_id ON public.announcement_reactions USING btree (account_id, announcement_id, name)",
        ),
        "index_conversations_on_uri" => Some(
            "CREATE UNIQUE INDEX index_conversations_on_uri ON public.conversations USING btree (uri text_pattern_ops) WHERE uri IS NOT NULL",
        ),
        "index_custom_emojis_on_shortcode_and_domain" => Some(
            "CREATE UNIQUE INDEX index_custom_emojis_on_shortcode_and_domain ON public.custom_emojis USING btree (shortcode, domain)",
        ),
        "index_custom_emoji_categories_on_name" => Some(
            "CREATE UNIQUE INDEX index_custom_emoji_categories_on_name ON public.custom_emoji_categories USING btree (name)",
        ),
        "index_domain_allows_on_domain" => Some(
            "CREATE UNIQUE INDEX index_domain_allows_on_domain ON public.domain_allows USING btree (domain)",
        ),
        "index_domain_blocks_on_domain" => Some(
            "CREATE UNIQUE INDEX index_domain_blocks_on_domain ON public.domain_blocks USING btree (domain)",
        ),
        "index_unavailable_domains_on_domain" => Some(
            "CREATE UNIQUE INDEX index_unavailable_domains_on_domain ON public.unavailable_domains USING btree (domain)",
        ),
        "index_email_domain_blocks_on_domain" => Some(
            "CREATE UNIQUE INDEX index_email_domain_blocks_on_domain ON public.email_domain_blocks USING btree (domain)",
        ),
        "index_media_attachments_on_shortcode" => Some(
            "CREATE UNIQUE INDEX index_media_attachments_on_shortcode ON public.media_attachments USING btree (shortcode text_pattern_ops) WHERE shortcode IS NOT NULL",
        ),
        "index_preview_cards_on_url" => Some(
            "CREATE UNIQUE INDEX index_preview_cards_on_url ON public.preview_cards USING btree (url)",
        ),
        "index_statuses_on_uri" => Some(
            "CREATE UNIQUE INDEX index_statuses_on_uri ON public.statuses USING btree (uri text_pattern_ops) WHERE uri IS NOT NULL",
        ),
        "index_accounts_on_username_and_domain_lower" => Some(
            "CREATE UNIQUE INDEX index_accounts_on_username_and_domain_lower ON public.accounts USING btree (lower(username), COALESCE(lower(domain), ''))",
        ),
        "index_tags_on_name_lower_btree" => Some(
            "CREATE UNIQUE INDEX index_tags_on_name_lower_btree ON public.tags USING btree (lower(name) text_pattern_ops)",
        ),
        "index_webauthn_credentials_on_external_id" => Some(
            "CREATE UNIQUE INDEX index_webauthn_credentials_on_external_id ON public.webauthn_credentials USING btree (external_id)",
        ),
        "index_webhooks_on_url" => {
            Some("CREATE UNIQUE INDEX index_webhooks_on_url ON public.webhooks USING btree (url)")
        }
        _ => None,
    }
}

async fn restore_indexes(pool: &PgPool, definitions: &[String]) -> Result<(), sqlx::Error> {
    for definition in definitions {
        sqlx::query(sqlx::AssertSqlSafe(definition.as_str()))
            .execute(pool)
            .await?;
    }
    Ok(())
}

async fn duplicate_groups(
    pool: &PgPool,
    table: &str,
    expression: &str,
    without_nulls: bool,
) -> Result<Vec<Vec<i64>>, sqlx::Error> {
    let filter = if without_nulls {
        format!("WHERE {expression} IS NOT NULL")
    } else {
        String::new()
    };
    sqlx::query_scalar::<_, Vec<i64>>(sqlx::AssertSqlSafe(format!(
        "SELECT array_agg(id ORDER BY id) FROM {table} {filter} GROUP BY {expression} HAVING COUNT(*)>1"
    )))
    .fetch_all(pool)
    .await
}

async fn delete_ids(
    transaction: &mut Transaction<'_, Postgres>,
    table: &str,
    ids: &[i64],
) -> Result<(), sqlx::Error> {
    if !ids.is_empty() {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE id=ANY($1)"
        )))
        .bind(ids)
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

pub type ReferenceSpec<'a> = &'a [(&'a str, &'a [&'a str])];

pub const ACCOUNT_MERGE_REFERENCES: ReferenceSpec<'static> = &[
    (
        "account_id",
        &[
            "statuses",
            "status_pins",
            "media_attachments",
            "polls",
            "reports",
            "tombstones",
            "favourites",
            "follows",
            "follow_requests",
            "blocks",
            "mutes",
            "account_moderation_notes",
            "account_pins",
            "account_stats",
            "list_accounts",
            "poll_votes",
            "mentions",
            "account_deletion_requests",
            "account_notes",
            "follow_recommendation_suppressions",
            "appeals",
            "bulk_imports",
            "tag_follows",
        ],
    ),
    (
        "from_account_id",
        &[
            "notifications",
            "notification_permissions",
            "notification_requests",
        ],
    ),
    (
        "target_account_id",
        &[
            "follows",
            "follow_requests",
            "blocks",
            "mutes",
            "account_moderation_notes",
            "account_pins",
            "account_notes",
        ],
    ),
    ("reference_account_id", &["canonical_email_blocks"]),
    ("local_account_id", &["severed_relationships"]),
    ("remote_account_id", &["severed_relationships"]),
];

pub async fn move_references(
    connection: &mut PgConnection,
    references: ReferenceSpec<'_>,
    from: i64,
    to: i64,
) -> Result<(), sqlx::Error> {
    for (column, tables) in references {
        for table in *tables {
            move_rows(connection, table, column, from, to).await?;
        }
    }
    Ok(())
}

async fn move_rows(
    connection: &mut PgConnection,
    table: &str,
    column: &str,
    from: i64,
    to: i64,
) -> Result<(), sqlx::Error> {
    let exists = sqlx::query_scalar::<_, Option<String>>("SELECT to_regclass($1)::text")
        .bind(format!("public.{table}"))
        .fetch_one(&mut *connection)
        .await?
        .is_some();
    if !exists {
        return Ok(());
    }
    let ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} WHERE {column}=$1 ORDER BY id"
    )))
    .bind(from)
    .fetch_all(&mut *connection)
    .await?;
    for id in ids {
        let mut savepoint = connection.begin().await?;
        let result = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET {column}=$2 WHERE id=$1"
        )))
        .bind(id)
        .bind(to)
        .execute(&mut *savepoint)
        .await;
        match result {
            Ok(_) => savepoint.commit().await?,
            Err(error) if crate::error::is_unique_violation(&error) => {
                savepoint.rollback().await?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

async fn delete_duplicates(
    pool: &PgPool,
    table: &str,
    expression: &str,
    without_nulls: bool,
    keep_last: bool,
) -> Result<(), sqlx::Error> {
    let groups = duplicate_groups(pool, table, expression, without_nulls).await?;
    let mut transaction = pool.begin().await?;
    for mut ids in groups {
        if keep_last {
            ids.pop();
            delete_ids(&mut transaction, table, &ids).await?;
        } else {
            delete_ids(&mut transaction, table, &ids[1..]).await?;
        }
    }
    transaction.commit().await?;
    Ok(())
}

async fn indexed_delete_duplicates(
    pool: &PgPool,
    table: &str,
    expression: &str,
    without_nulls: bool,
    keep_last: bool,
    indexes: &[&str],
) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, indexes).await?;
    let result = delete_duplicates(pool, table, expression, without_nulls, keep_last).await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_users(pool: &PgPool, messages: &mut Vec<String>) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(
        pool,
        &[
            "index_users_on_confirmation_token",
            "index_users_on_email",
            "index_users_on_remember_token",
            "index_users_on_reset_password_token",
        ],
    )
    .await?;
    let result = async {
        let emails: Vec<String> = sqlx::query_scalar(
            "SELECT email FROM users GROUP BY email HAVING COUNT(*)>1",
        )
        .fetch_all(pool)
        .await?;
        for email in emails {
            let users: Vec<(i64, String)> = sqlx::query_as(
                "SELECT users.id,CASE WHEN accounts.domain IS NULL THEN accounts.username ELSE accounts.username||'@'||accounts.domain END FROM users JOIN accounts ON accounts.id=users.account_id WHERE users.email=$1 ORDER BY users.updated_at DESC,users.id DESC",
            )
            .bind(&email)
            .fetch_all(pool)
            .await?;
            messages.push(format!("Multiple users registered with e-mail address {email}."));
            messages.push(format!(
                "e-mail will be disabled for the following accounts: {}",
                users.iter().skip(1).map(|(_, acct)| acct.as_str()).collect::<Vec<_>>().join(", ")
            ));
            messages.push("Please reach out to them and set another address with `tootctl account modify` or delete them.".to_owned());
            for (index, (id, _)) in users.iter().skip(1).enumerate() {
                sqlx::query("UPDATE users SET email=$2,updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1")
                    .bind(id)
                    .bind(format!("{index} {email}"))
                    .execute(pool)
                .await?;
            }
        }
        let confirmation_tokens: Vec<String> = sqlx::query_scalar(
            "SELECT confirmation_token FROM users WHERE confirmation_token IS NOT NULL GROUP BY confirmation_token HAVING COUNT(*)>1",
        )
        .fetch_all(pool)
        .await?;
        for token in confirmation_tokens {
            let accounts: Vec<String> = sqlx::query_scalar(
                "SELECT CASE WHEN accounts.domain IS NULL THEN accounts.username ELSE accounts.username||'@'||accounts.domain END FROM users JOIN accounts ON accounts.id=users.account_id WHERE users.confirmation_token=$1 ORDER BY users.created_at DESC,users.id DESC OFFSET 1",
            )
            .bind(token)
            .fetch_all(pool)
            .await?;
            messages.push(format!(
                "Unsetting confirmation token for those accounts: {}",
                accounts.join(", ")
            ));
        }
        sqlx::query(
            "WITH ranked AS (SELECT id,row_number() OVER (PARTITION BY confirmation_token ORDER BY created_at DESC,id DESC) AS position FROM users WHERE confirmation_token IS NOT NULL) UPDATE users SET confirmation_token=NULL,updated_at=(now() AT TIME ZONE 'UTC') FROM ranked WHERE users.id=ranked.id AND ranked.position>1",
        )
        .execute(pool)
        .await?;
        let password_tokens: Vec<String> = sqlx::query_scalar(
            "SELECT reset_password_token FROM users WHERE reset_password_token IS NOT NULL GROUP BY reset_password_token HAVING COUNT(*)>1",
        )
        .fetch_all(pool)
        .await?;
        for token in password_tokens {
            let accounts: Vec<String> = sqlx::query_scalar(
                "SELECT CASE WHEN accounts.domain IS NULL THEN accounts.username ELSE accounts.username||'@'||accounts.domain END FROM users JOIN accounts ON accounts.id=users.account_id WHERE users.reset_password_token=$1 ORDER BY users.updated_at DESC,users.id DESC OFFSET 1",
            )
            .bind(token)
            .fetch_all(pool)
            .await?;
            messages.push(format!(
                "Unsetting password reset token for those accounts: {}",
                accounts.join(", ")
            ));
        }
        sqlx::query(
            "WITH ranked AS (SELECT id,row_number() OVER (PARTITION BY reset_password_token ORDER BY updated_at DESC,id DESC) AS position FROM users WHERE reset_password_token IS NOT NULL) UPDATE users SET reset_password_token=NULL,updated_at=(now() AT TIME ZONE 'UTC') FROM ranked WHERE users.id=ranked.id AND ranked.position>1",
        )
        .execute(pool)
        .await?;
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_domain_blocks(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, &["index_domain_blocks_on_domain"]).await?;
    let result = async {
        let domains: Vec<String> = sqlx::query_scalar(
            "SELECT domain FROM domain_blocks GROUP BY domain HAVING COUNT(*)>1",
        )
        .fetch_all(pool)
        .await?;
        for domain in domains {
            let ids: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM domain_blocks WHERE domain=$1 ORDER BY CASE severity WHEN 1 THEN 3 WHEN 0 THEN 2 ELSE 1 END DESC,id DESC",
            )
            .bind(&domain)
            .fetch_all(pool)
            .await?;
            let reference = ids[0];
            sqlx::query(
                "UPDATE domain_blocks SET reject_media=(SELECT bool_or(reject_media) FROM domain_blocks WHERE id=ANY($2)),reject_reports=(SELECT bool_or(reject_reports) FROM domain_blocks WHERE id=ANY($2)),private_comment=(SELECT private_comment FROM domain_blocks WHERE id=ANY($2) AND private_comment IS NOT NULL AND btrim(private_comment)<>'' ORDER BY CASE severity WHEN 1 THEN 3 WHEN 0 THEN 2 ELSE 1 END DESC,id DESC LIMIT 1),public_comment=(SELECT public_comment FROM domain_blocks WHERE id=ANY($2) AND public_comment IS NOT NULL AND btrim(public_comment)<>'' ORDER BY CASE severity WHEN 1 THEN 3 WHEN 0 THEN 2 ELSE 1 END DESC,id DESC LIMIT 1),updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1",
            )
            .bind(reference)
            .bind(&ids)
            .execute(pool)
            .await?;
            let mut transaction = pool.begin().await?;
            delete_ids(&mut transaction, "domain_blocks", &ids[1..]).await?;
            transaction.commit().await?;
        }
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_conversations(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, &["index_conversations_on_uri"]).await?;
    let result = async {
        let groups = duplicate_groups(pool, "conversations", "uri", true).await?;
        for ids in groups {
            let reference = *ids.last().expect("duplicate group");
            let mut transaction = pool.begin().await?;
            for duplicate in ids.iter().rev().skip(1) {
                move_rows(
                    &mut transaction,
                    "conversation_mutes",
                    "conversation_id",
                    *duplicate,
                    reference,
                )
                .await?;
                move_rows(
                    &mut transaction,
                    "account_conversations",
                    "conversation_id",
                    *duplicate,
                    reference,
                )
                .await?;
                delete_ids(&mut transaction, "conversations", &[*duplicate]).await?;
            }
            transaction.commit().await?;
        }
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_custom_emojis(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, &["index_custom_emojis_on_shortcode_and_domain"]).await?;
    let result = async {
        let groups = duplicate_groups(pool, "custom_emojis", "shortcode,domain", false).await?;
        for ids in groups {
            let reference = *ids.last().expect("duplicate group");
            let mut transaction = pool.begin().await?;
            for duplicate in ids.iter().rev().skip(1) {
                move_rows(
                    &mut transaction,
                    "announcement_reactions",
                    "custom_emoji_id",
                    *duplicate,
                    reference,
                )
                .await?;
                delete_ids(&mut transaction, "custom_emojis", &[*duplicate]).await?;
            }
            transaction.commit().await?;
        }
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_custom_emoji_categories(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, &["index_custom_emoji_categories_on_name"]).await?;
    let result = async {
        let groups = duplicate_groups(pool, "custom_emoji_categories", "name", false).await?;
        for ids in groups {
            let reference = *ids.last().expect("duplicate group");
            sqlx::query("UPDATE custom_emojis SET category_id=$1 WHERE category_id=ANY($2)")
                .bind(reference)
                .bind(&ids[..ids.len() - 1])
                .execute(pool)
                .await?;
            let mut transaction = pool.begin().await?;
            delete_ids(
                &mut transaction,
                "custom_emoji_categories",
                &ids[..ids.len() - 1],
            )
            .await?;
            transaction.commit().await?;
        }
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_email_domain_blocks(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, &["index_email_domain_blocks_on_domain"]).await?;
    let result = async {
        let domains: Vec<String> = sqlx::query_scalar(
            "SELECT domain FROM email_domain_blocks GROUP BY domain HAVING COUNT(*)>1",
        )
        .fetch_all(pool)
        .await?;
        for domain in domains {
            let ids: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM email_domain_blocks WHERE domain=$1 ORDER BY parent_id ASC NULLS FIRST,id ASC",
            )
            .bind(domain)
            .fetch_all(pool)
            .await?;
            let mut transaction = pool.begin().await?;
            delete_ids(&mut transaction, "email_domain_blocks", &ids[1..]).await?;
            transaction.commit().await?;
        }
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_media_attachments(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, &["index_media_attachments_on_shortcode"]).await?;
    let result = sqlx::query(
        "WITH ranked AS (SELECT id,row_number() OVER (PARTITION BY shortcode ORDER BY id) AS position FROM media_attachments WHERE shortcode IS NOT NULL) UPDATE media_attachments SET shortcode=NULL,updated_at=(now() AT TIME ZONE 'UTC') FROM ranked WHERE media_attachments.id=ranked.id AND ranked.position>1",
    )
    .execute(pool)
    .await
    .map(|_| ());
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn deduplicate_statuses(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(pool, &["index_statuses_on_uri"]).await?;
    let result = async {
        let uris: Vec<String> = sqlx::query_scalar(
            "SELECT uri FROM statuses WHERE uri IS NOT NULL GROUP BY uri HAVING COUNT(*)>1",
        )
        .fetch_all(pool)
        .await?;
        for uri in uris {
            let statuses: Vec<(i64, i64)> =
                sqlx::query_as("SELECT id,account_id FROM statuses WHERE uri=$1 ORDER BY id ASC")
                    .bind(uri)
                    .fetch_all(pool)
                    .await?;
            let reference = statuses[0];
            let mut transaction = pool.begin().await?;
            for (duplicate, account_id) in statuses.iter().skip(1) {
                if *account_id == reference.1 {
                    for table in ["favourites", "mentions", "polls", "bookmarks"] {
                        move_rows(
                            &mut transaction,
                            table,
                            "status_id",
                            *duplicate,
                            reference.0,
                        )
                        .await?;
                    }
                    move_rows(
                        &mut transaction,
                        "status_pins",
                        "status_id",
                        *duplicate,
                        reference.0,
                    )
                    .await?;
                    move_rows(
                        &mut transaction,
                        "statuses",
                        "in_reply_to_id",
                        *duplicate,
                        reference.0,
                    )
                    .await?;
                    move_rows(
                        &mut transaction,
                        "statuses",
                        "reblog_of_id",
                        *duplicate,
                        reference.0,
                    )
                    .await?;
                }
                delete_ids(&mut transaction, "statuses", &[*duplicate]).await?;
            }
            transaction.commit().await?;
        }
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn local_account_choices(
    pool: &PgPool,
    ids: &[i64],
) -> Result<Vec<LocalAccountChoice>, sqlx::Error> {
    sqlx::query_as::<_, (i64, String, chrono::NaiveDateTime, chrono::NaiveDateTime, Option<chrono::NaiveDateTime>, Option<i64>, Option<chrono::NaiveDateTime>)>(
        "SELECT accounts.id,accounts.username,accounts.created_at,accounts.updated_at,users.last_sign_in_at,account_stats.statuses_count,account_stats.last_status_at FROM accounts LEFT JOIN users ON users.account_id=accounts.id LEFT JOIN account_stats ON account_stats.account_id=accounts.id WHERE accounts.id=ANY($1) ORDER BY accounts.id DESC",
    )
    .bind(ids)
    .fetch_all(pool)
    .await
    .map(|rows| rows.into_iter().map(|row| LocalAccountChoice {
        id: row.0,
        username: row.1,
        created_at: row.2,
        updated_at: row.3,
        last_sign_in_at: row.4,
        statuses_count: row.5.unwrap_or(0),
        last_status_at: row.6,
    }).collect())
}

async fn deduplicate_accounts<F>(
    pool: &PgPool,
    choose: &mut F,
    messages: &mut Vec<String>,
) -> Result<(), Error>
where
    F: FnMut(&[LocalAccountChoice]) -> Result<usize, Error>,
{
    let definitions = drop_indexes(pool, &["index_accounts_on_username_and_domain_lower"]).await?;
    let result = async {
        let groups = duplicate_groups(
            pool,
            "accounts",
            "lower(username),COALESCE(lower(domain),'')",
            false,
        )
        .await?;
        for ids in groups {
            let local: bool = sqlx::query_scalar("SELECT domain IS NULL FROM accounts WHERE id=$1")
                .bind(ids[0])
                .fetch_one(pool)
                .await?;
            if local {
                let choices = local_account_choices(pool, &ids).await?;
                let selected = choose(&choices)?;
                if selected >= choices.len() {
                    return Err(Error::InvalidSelection);
                }
                let keep = choices[selected].id;
                let base = choices[0].username.clone();
                let mut suffix = 0_i64;
                for account in choices.iter().filter(|account| account.id != keep) {
                    loop {
                        suffix += 1;
                        let username = format!("{}_{suffix}", account.username);
                        let exists: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM accounts WHERE domain IS NULL AND lower(username)=lower($1))",
                        )
                        .bind(&username)
                        .fetch_one(pool)
                        .await?;
                        if !exists {
                            sqlx::query("UPDATE accounts SET username=$2,updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1")
                                .bind(account.id)
                                .bind(username)
                                .execute(pool)
                                .await?;
                            break;
                        }
                    }
                }
                messages.push(format!("Renamed duplicate local accounts for username '{base}'."));
            } else {
                let accounts: Vec<(i64, String)> = sqlx::query_as(
                    "SELECT id,public_key FROM accounts WHERE id=ANY($1) ORDER BY updated_at DESC,id DESC",
                )
                .bind(&ids)
                .fetch_all(pool)
                .await?;
                let reference = &accounts[0];
                for duplicate in accounts.iter().skip(1) {
                    let mut transaction = pool.begin().await?;
                    if duplicate.1 == reference.1 {
                        move_references(&mut transaction, ACCOUNT_MERGE_REFERENCES, duplicate.0, reference.0).await?;
                    }
                    delete_ids(&mut transaction, "accounts", &[duplicate.0]).await?;
                    transaction.commit().await?;
                }
            }
        }
        Ok::<_, Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored?;
    for index in [
        "search_index",
        "index_accounts_on_uri",
        "index_accounts_on_url",
        "index_accounts_on_domain_and_id",
    ] {
        reindex_if_exists(pool, index).await?;
    }
    Ok(())
}

async fn deduplicate_tags(pool: &PgPool) -> Result<(), sqlx::Error> {
    let definitions = drop_indexes(
        pool,
        &["index_tags_on_name_lower", "index_tags_on_name_lower_btree"],
    )
    .await?;
    let result = async {
        let names: Vec<String> = sqlx::query_scalar(
            "SELECT lower(name) FROM tags GROUP BY lower(name) HAVING COUNT(*)>1",
        )
        .fetch_all(pool)
        .await?;
        for name in names {
            let ids: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM tags WHERE lower(name)=$1 ORDER BY ((usable::int)+(trendable::int)+(listable::int)) DESC,id DESC",
            )
            .bind(name)
            .fetch_all(pool)
            .await?;
            let reference = ids[0];
            let mut transaction = pool.begin().await?;
            for duplicate in ids.iter().skip(1) {
                move_rows(&mut transaction, "featured_tags", "tag_id", *duplicate, reference).await?;
                delete_ids(&mut transaction, "tags", &[*duplicate]).await?;
            }
            transaction.commit().await?;
        }
        Ok::<_, sqlx::Error>(())
    }
    .await;
    let restored = restore_indexes(pool, &definitions).await;
    result?;
    restored
}

async fn reindex_if_exists(pool: &PgPool, name: &str) -> Result<(), sqlx::Error> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_indexes WHERE schemaname='public' AND indexname=$1)",
    )
    .bind(name)
    .fetch_one(pool)
    .await?;
    if exists {
        sqlx::query(sqlx::AssertSqlSafe(format!("REINDEX INDEX \"{name}\"")))
            .execute(pool)
            .await?;
    }
    Ok(())
}

async fn optional_indexed_delete_duplicates(
    pool: &PgPool,
    table: &str,
    expression: &str,
    keep_last: bool,
    index: &str,
) -> Result<(), sqlx::Error> {
    if table_exists(pool, table).await? {
        indexed_delete_duplicates(pool, table, expression, false, keep_last, &[index]).await?;
    }
    Ok(())
}

pub async fn fix_duplicates<F>(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    mut choose: F,
) -> Result<Summary, Error>
where
    F: FnMut(&[LocalAccountChoice]) -> Result<usize, Error>,
{
    sqlx::query("SET statement_timeout=0").execute(pool).await?;
    let mut messages = Vec::new();
    messages.push("Deduplicating user records…".to_owned());
    deduplicate_users(pool, &mut messages).await?;
    messages.push("Restoring users indexes…".to_owned());
    messages.push("Removing duplicate account domain blocks…".to_owned());
    indexed_delete_duplicates(
        pool,
        "account_domain_blocks",
        "account_id,domain",
        false,
        false,
        &["index_account_domain_blocks_on_account_id_and_domain"],
    )
    .await?;
    messages.push("Restoring account domain blocks indexes…".to_owned());
    if table_exists(pool, "account_identity_proofs").await? {
        messages.push("Removing duplicate account identity proofs…".to_owned());
        optional_indexed_delete_duplicates(
            pool,
            "account_identity_proofs",
            "account_id,provider,provider_username",
            true,
            "index_account_proofs_on_account_and_provider_and_username",
        )
        .await?;
        messages.push("Restoring account identity proofs indexes…".to_owned());
    }
    if table_exists(pool, "announcement_reactions").await? {
        messages.push("Removing duplicate announcement reactions…".to_owned());
        optional_indexed_delete_duplicates(
            pool,
            "announcement_reactions",
            "account_id,announcement_id,name",
            true,
            "index_announcement_reactions_on_account_id_and_announcement_id",
        )
        .await?;
        messages.push("Restoring announcement_reactions indexes…".to_owned());
    }
    messages.push("Deduplicating conversations…".to_owned());
    deduplicate_conversations(pool).await?;
    messages.push("Restoring conversations indexes…".to_owned());
    messages.push("Deduplicating custom_emojis…".to_owned());
    deduplicate_custom_emojis(pool).await?;
    messages.push("Restoring custom_emojis indexes…".to_owned());
    messages.push("Deduplicating custom_emoji_categories…".to_owned());
    deduplicate_custom_emoji_categories(pool).await?;
    messages.push("Restoring custom_emoji_categories indexes…".to_owned());
    messages.push("Deduplicating domain_allows…".to_owned());
    indexed_delete_duplicates(
        pool,
        "domain_allows",
        "domain",
        false,
        true,
        &["index_domain_allows_on_domain"],
    )
    .await?;
    messages.push("Restoring domain_allows indexes…".to_owned());
    messages.push("Deduplicating domain_blocks…".to_owned());
    deduplicate_domain_blocks(pool).await?;
    messages.push("Restoring domain_blocks indexes…".to_owned());
    if table_exists(pool, "unavailable_domains").await? {
        messages.push("Deduplicating unavailable_domains…".to_owned());
        optional_indexed_delete_duplicates(
            pool,
            "unavailable_domains",
            "domain",
            true,
            "index_unavailable_domains_on_domain",
        )
        .await?;
        messages.push("Restoring unavailable_domains indexes…".to_owned());
    }
    messages.push("Deduplicating email_domain_blocks…".to_owned());
    deduplicate_email_domain_blocks(pool).await?;
    messages.push("Restoring email_domain_blocks indexes…".to_owned());
    messages.push("Deduplicating media_attachments…".to_owned());
    deduplicate_media_attachments(pool).await?;
    messages.push("Restoring media_attachments indexes…".to_owned());
    messages.push("Deduplicating preview_cards…".to_owned());
    indexed_delete_duplicates(
        pool,
        "preview_cards",
        "url",
        false,
        true,
        &["index_preview_cards_on_url"],
    )
    .await?;
    messages.push("Restoring preview_cards indexes…".to_owned());
    messages.push("Deduplicating statuses…".to_owned());
    deduplicate_statuses(pool).await?;
    messages.push("Restoring statuses indexes…".to_owned());
    messages.push("Deduplicating accounts… for local accounts, you will be asked to chose which account to keep unchanged.".to_owned());
    deduplicate_accounts(pool, &mut choose, &mut messages).await?;
    messages.push("Restoring index_accounts_on_username_and_domain_lower…".to_owned());
    messages.push("Reindexing textual indexes on accounts…".to_owned());
    messages.push("Deduplicating tags…".to_owned());
    deduplicate_tags(pool).await?;
    messages.push("Restoring tags indexes…".to_owned());
    if table_exists(pool, "webauthn_credentials").await? {
        messages.push("Deduplicating webauthn_credentials…".to_owned());
        optional_indexed_delete_duplicates(
            pool,
            "webauthn_credentials",
            "external_id",
            true,
            "index_webauthn_credentials_on_external_id",
        )
        .await?;
        messages.push("Restoring webauthn_credentials indexes…".to_owned());
    }
    if table_exists(pool, "webhooks").await? {
        messages.push("Deduplicating webhooks…".to_owned());
        optional_indexed_delete_duplicates(pool, "webhooks", "url", true, "index_webhooks_on_url")
            .await?;
        messages.push("Restoring webhooks indexes…".to_owned());
    }
    if table_exists(pool, "software_updates").await? {
        sqlx::query("DELETE FROM software_updates")
            .execute(pool)
            .await?;
    }
    if table_exists(pool, "instances").await? {
        sqlx::query("REFRESH MATERIALIZED VIEW CONCURRENTLY instances")
            .execute(pool)
            .await?;
    }
    crate::support::mastodon::cli::cache::clear(Some(redis)).await?;
    messages.push("Finished!".to_owned());
    Ok(Summary { messages })
}

pub fn output(summary: &Summary) -> String {
    let mut output = summary.messages.join("\n");
    if !output.is_empty() {
        output.push('\n');
    }
    output
}
