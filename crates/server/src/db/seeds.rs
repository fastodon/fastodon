use sqlx::PgPool;

use crate::error::AppResult;

const EXACT_USERNAME_BLOCKS: [&str; 21] = [
    "abuse",
    "account",
    "accounts",
    "admin",
    "administration",
    "administrator",
    "admins",
    "help",
    "helpdesk",
    "instance",
    "mod",
    "moderator",
    "moderators",
    "mods",
    "owner",
    "root",
    "security",
    "server",
    "staff",
    "support",
    "webmaster",
];

const PARTIAL_USERNAME_BLOCKS: [&str; 2] = ["mastodon", "mastadon"];

pub async fn run(pool: &PgPool) -> AppResult<()> {
    seed_web_application(pool).await?;
    crate::models::account::representative(pool).await?;
    seed_roles(pool).await?;
    seed_username_blocks(pool).await?;
    Ok(())
}

async fn seed_web_application(pool: &PgPool) -> AppResult<()> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM oauth_applications WHERE superapp = TRUE)")
            .fetch_one(pool)
            .await?;
    if !exists {
        crate::vendor::doorkeeper::application::Application::create(
            pool,
            &crate::vendor::doorkeeper::application::NewApplication {
                name: "Web".to_owned(),
                redirect_uri: crate::vendor::doorkeeper::OOB_REDIRECT_URIS[0].to_owned(),
                scopes: "read write follow push".to_owned(),
                confidential: true,
                superapp: true,
                ..Default::default()
            },
        )
        .await?;
    }
    Ok(())
}

async fn seed_roles(pool: &PgPool) -> AppResult<()> {
    crate::models::user_role::UserRoleRow::everyone(pool).await?;
    for role in crate::config::roles::DEFAULT_ROLES {
        sqlx::query(
            "INSERT INTO user_roles \
                 (name, position, permissions, highlighted, created_at, updated_at) \
             SELECT $1, $2, $3, TRUE, now(), now() \
             WHERE NOT EXISTS (SELECT 1 FROM user_roles WHERE name = $1)",
        )
        .bind(role.name)
        .bind(role.position)
        .bind(role.permissions)
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn seed_username_blocks(pool: &PgPool) -> AppResult<()> {
    for username in EXACT_USERNAME_BLOCKS {
        let _ = crate::models::username_block::create(pool, username, true, false).await?;
    }
    for username in PARTIAL_USERNAME_BLOCKS {
        let _ = crate::models::username_block::create(pool, username, false, false).await?;
    }
    Ok(())
}
